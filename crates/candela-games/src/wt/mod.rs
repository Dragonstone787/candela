//! The built-in War Thunder integration.
//!
//! War Thunder runs a telemetry server on `http://127.0.0.1:8111` while the game
//! runs. This source reads:
//! - `/map_info.json`: `valid` is true while a battle is loaded (the match),
//! - `/indicators`: the vehicle's gauges; `army` is `air` or `tank`, `type` the
//!   vehicle (`dummy_plane` while loading); tanks report `crew_total`,
//!   `crew_current`, `gear`, `gear_neutral`, `rpm` and `speed` (km/h),
//! - `/state`: flight values of aircraft (`valid`, `H, m`, `IAS, km/h`, `Ny`,
//!   `Mfuel, kg`, `Mfuel0, kg`, `throttle 1, %`, `gear, %`, ...),
//! - `/mission.json`: `status` (`running`, `success`, `fail`) and objectives,
//! - `/hudmsg?lastEvt=N&lastDmg=M`: HUD and damage messages newer than the ids
//!   given ("X (Tiger E) destroyed Y (T-34)").
//!
//! The values go through the same rules engine as user adapters (a built-in rule
//! set over the combined document `{state, indicators, mission, map_info,
//! derived}`, where `derived` holds values computed here, such as the fuel
//! fraction). HUD messages are read by [`hud`], which needs the player's name to
//! tell their kills from everyone else's: the `player_name` setting, or, when the
//! user turned on `find_name_in_logs`, the name the game wrote to its log when
//! the player logged in ([`nick`]).
//!
//! # Overspeed
//!
//! Every aircraft has a structural speed limit: an indicated airspeed and a Mach
//! number above which its wings are damaged or torn off. Low down the airspeed
//! limit comes first; high up, where the air is thin, a jet like the MiG-21
//! reaches its Mach limit at a much lower airspeed. While the player flies an
//! aircraft whose limits [`limits`] knows (from a file of the user's), with valid
//! `/state` values, `wt.overspeed_margin` is how close it is to the nearer limit
//! (`IAS, km/h` over the airspeed limit or `M` over the Mach limit, whichever is
//! higher: 1 at the limit), and the state `wt.overspeed` turns on at the
//! `overspeed_warning` margin (95 % unless set) and off 3 points lower. The
//! event `wt.overspeed` fires each time it turns on (also when Candela connects
//! during a dive: a state, unlike the rule events, has no baseline to wait for),
//! and the default reaction holds the LEDs red while it lasts. Tanks, ships,
//! helicopters, swing-wing aircraft (the
//! telemetry doesn't say how their wings are swept), aircraft the table doesn't
//! know, the hangar, loading screens, invalid telemetry and the time after the
//! player was shot down (until the next vehicle) get no warning.
//!
//! # Over-G
//!
//! The wings also break when the aircraft pulls (or pushes) too hard. The table
//! knows the load each aircraft's wings break at ([`limits::Load`]); with the
//! aircraft's mass in flight (its empty mass, oil and the fuel `/state` says is
//! left, `Mfuel, kg`) that is a G limit either way. `wt.overg_margin` is how
//! close the load factor (`Ny`) is to the limit the way it goes (1 at the limit),
//! and the state and event `wt.overg` work as overspeed's do, from the
//! `overg_warning` margin (90 % unless set) to 3 points lower, with the same
//! exclusions; swing-wing aircraft have the weakest wing position's limit, so
//! they are warned too. Bombs, rockets and missiles carried aren't in the
//! telemetry, so a loaded aircraft's wings break a little sooner. The default
//! reaction holds the LEDs a steady amber while it lasts.
//!
//! The game counts as running only while the telemetry answers like War
//! Thunder's: `/map_info.json` (checked first), `/indicators` and `/state` with a
//! boolean `valid`, `/mission.json` with its `status`, `/hudmsg` with its message
//! lists. Another program on the port, error pages and other JSON don't count,
//! so they never hold back automatic updates or switch profiles. One endpoint
//! failing while others answer is a problem noted, not the game ending.
//!
//! The only address this talks to is the configured telemetry URL (GET
//! requests, no proxy, no redirects followed). Nothing is sent to or fetched from
//! Gaijin's servers; the name search reads local files only.

mod hud;
mod limits;
pub(crate) mod nick;
mod phrases;

use crate::WarThunderConfig;
use crate::core::AdapterCore;
use crate::def::{self, check_name, compile_regex, full_name};
use crate::http::{self, FetchError};
use crate::json;
use crate::process::ProcessWatcher;
use crate::rules::RuleEngine;
use candela_core::{
    Event, EventDesc, GameSource, GameStatus, GameUpdate, SignalDesc, SourceDiagnostics,
};
use limits::{Aircraft, Table, Wing};
use phrases::Phrases;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Id, also the prefix of every signal and event (`wt.throttle`, `wt.kill`).
pub(crate) const ID: &str = "wt";
/// Display name.
pub(crate) const NAME: &str = "War Thunder";
/// The game's program, in the `win64` folder of the game folder.
pub(crate) const PROCESS: &str = "aces.exe";
/// War Thunder's Steam app id.
pub(crate) const STEAM_APP: u32 = 236_390;
/// The user's table of aircraft limits, next to the configuration file.
pub(crate) const LIMITS_FILE: &str = limits::FILE;
/// The user's list of more HUD phrases, next to the configuration file.
pub(crate) const PHRASES_FILE: &str = phrases::FILE;
/// Where the overspeed warning starts unless set, as a fraction of the nearer
/// speed limit; and the margins that can be set.
pub(crate) const OVERSPEED_WARNING: f64 = 0.95;
pub(crate) const OVERSPEED_WARNING_RANGE: (f64, f64) = (0.5, 1.0);
/// How far below where it started the overspeed warning ends (so a speed
/// wavering at the margin doesn't make it flicker).
const OVERSPEED_RELEASE: f64 = 0.03;
/// Where the over-G warning starts unless set, as a fraction of the wings' G
/// limit the way the load goes; and the margins that can be set.
pub(crate) const OVERG_WARNING: f64 = 0.9;
pub(crate) const OVERG_WARNING_RANGE: (f64, f64) = (0.5, 1.0);
/// How far below where it started the over-G warning ends.
const OVERG_RELEASE: f64 = 0.03;

/// Poll interval in a match.
const MATCH_INTERVAL: Duration = Duration::from_millis(150);
/// Poll interval while the game runs but no battle is loaded.
const MENU_INTERVAL: Duration = Duration::from_millis(1000);
/// Poll interval while the game is not running.
const DOWN_INTERVAL: Duration = Duration::from_millis(2000);
/// Timeout of each request (the game answers in milliseconds).
const REQUEST_TIMEOUT: Duration = Duration::from_millis(800);
/// The game counts as gone after failing to answer for this long.
const GIVE_UP_AFTER: Duration = Duration::from_secs(5);
/// How often mission and map information are re-read in a match.
const SLOW_REFRESH: Duration = Duration::from_secs(1);
/// In a match without any HUD message for this long, check whether the message
/// ids started over.
const HUD_RESET_CHECK: Duration = Duration::from_secs(60);
/// Fuel fraction below which `wt.low_fuel` fires.
const LOW_FUEL: f64 = 0.1;
/// Most unknown HUD phrases written to the log.
const MAX_UNKNOWN_LOGGED: usize = 5;
/// While the game runs and the player's name is unknown, the game's log is
/// searched again this often (before the first battle; at each battle's start too).
const NAME_SEARCH_INTERVAL: Duration = Duration::from_secs(30);

/// Signals: names, paths into the combined document, descriptions.
fn signal_rules() -> Value {
    let s = |name: &str, desc: &str, unit: &str, range: [f64; 2]| {
        json!({ "name": name, "path": format!("/derived/{name}"), "description": desc,
                "unit": unit, "range": range })
    };
    json!([
        s("throttle", "Throttle (above 1 with WEP or afterburner)", "", [0.0, 1.0]),
        s("rpm", "Engine RPM", "rpm", [0.0, 3000.0]),
        s("speed", "Speed: indicated airspeed for aircraft, ground speed for tanks", "km/h", [0.0, 800.0]),
        s("altitude", "Altitude above sea level", "m", [0.0, 8000.0]),
        s("vertical_speed", "Climb (+) or sink (-) rate", "m/s", [-50.0, 50.0]),
        s("fuel", "Fuel left, as a fraction of the fuel loaded", "", [0.0, 1.0]),
        s("g_load", "G-load", "G", [0.0, 8.0]),
        s("mach", "Mach number", "", [0.0, 2.0]),
        s("aoa", "Angle of attack", "°", [-10.0, 30.0]),
        s("gear", "Landing gear (0 retracted, 1 down)", "", [0.0, 1.0]),
        s("flaps", "Flaps (0 retracted, 1 fully down)", "", [0.0, 1.0]),
        s("airbrake", "Air brake (0 closed, 1 open)", "", [0.0, 1.0]),
        s("oil_temp", "Oil temperature", "°C", [0.0, 150.0]),
        s("water_temp", "Engine temperature", "°C", [0.0, 150.0]),
        s("crew", "Tank crew left, as a fraction", "", [0.0, 1.0]),
        s("tank_gear", "Tank gear (0 neutral, negative reverse)", "", [-2.0, 8.0]),
        s("in_vehicle", "1 while you control a vehicle", "", [0.0, 1.0]),
        s("in_match", "1 while a battle is loaded", "", [0.0, 1.0]),
        s("kills", "Your kills in this battle (needs your in-game name)", "", [0.0, 10.0]),
        s("overspeed_margin", "How close your aircraft is to its nearer speed limit, airspeed or Mach (1 at \
           the limit; 0 when its limits are unknown)", "", [0.0, 1.0]),
        s("overspeed", "1 while your aircraft flies too fast for its airframe", "", [0.0, 1.0]),
        s("overg_margin", "How close your aircraft's G-load is to what its wings take, pulling or pushing (1 at \
           the limit; 0 when it is unknown)", "", [0.0, 1.0]),
        s("overg", "1 while your aircraft pulls or pushes near what its wings take", "", [0.0, 1.0]),
    ])
}

/// Event rules over the combined document, and HUD events (no path; fired here).
fn event_rules() -> Value {
    let in_vehicle = json!({ "path": "/derived/in_vehicle" });
    let in_match = json!({ "path": "/derived/in_match" });
    json!([
        { "name": "kill", "description": "You destroyed an enemy (needs player_name)" },
        { "name": "hit", "description": "You damaged or set fire to an enemy (needs player_name)" },
        { "name": "hit_taken", "description": "You were hit; the value is 0.5, or 1 for severe damage (needs player_name)" },
        { "name": "fire", "description": "You were set on fire (needs player_name)" },
        { "name": "destroyed", "description": "You were destroyed, shot down or crashed (needs player_name)" },
        { "name": "achievement", "description": "You earned an award; the text is its name (needs player_name)" },
        { "name": "crew_lost", "path": "/derived/crew_current", "on": "decrease",
          "key": "/derived/vehicle", "when": in_vehicle,
          "description": "Tank crew members were knocked out; the value is how many" },
        // Only where the vehicle reports its fuel: a tank's is 0 for want of it.
        { "name": "low_fuel", "path": "/derived/fuel", "on": "below", "threshold": LOW_FUEL,
          "key": "/derived/vehicle", "when": { "path": "/derived/fuel_known" }, "cooldown_ms": 60000,
          "description": "Fuel dropped below 10%" },
        { "name": "mission_success", "path": "/mission/status", "on": "match", "pattern": "(?i)^succ",
          "when": in_match, "description": "The mission was won" },
        { "name": "mission_fail", "path": "/mission/status", "on": "match", "pattern": "(?i)^fail",
          "when": in_match, "description": "The mission was lost" },
        { "name": "match_start", "path": "/derived/in_match", "on": "above", "threshold": 0.5,
          "description": "A battle was loaded" },
        { "name": "match_end", "path": "/derived/in_match", "on": "below", "threshold": 0.5,
          "description": "Back in the hangar" },
        { "name": "overspeed",
          "description": "Your aircraft flies too fast for its airframe (near its airspeed or Mach limit)" },
        { "name": "overg",
          "description": "Your aircraft pulls too many G for its wings (near what they take, pulling or pushing)" }
    ])
}

/// Where the source is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// The game does not answer.
    Down,
    /// The game answers; no battle is loaded.
    Menu,
    /// A battle is loaded.
    Match,
}

/// A user pattern for HUD messages: matching messages fire `event`.
struct HudPattern {
    re: Regex,
    event: String,
}

/// The War Thunder source.
pub(crate) struct WarThunderSource {
    base: String,
    agent: ureq::Agent,
    core: AdapterCore,
    /// The `player_name` setting.
    configured_player: Option<String>,
    /// The name in use: the setting, or the name found in the game's log.
    player: Option<String>,
    /// Look for the name in the game's log when the setting is empty (the
    /// `find_name_in_logs` setting).
    find_player: bool,
    /// The `game_logs` setting.
    game_logs: Option<PathBuf>,
    /// When to search the game's log for the name again (while it is unknown).
    next_name_search: Option<Instant>,
    /// A failed search was reported (once per game run).
    name_search_reported: bool,
    /// The `hud_patterns` setting, compiled again when the name changes.
    pattern_specs: Vec<crate::HudPattern>,
    patterns: Vec<HudPattern>,
    phase: Phase,
    /// The HUD cursors below point at the newest messages.
    hud_ready: bool,
    /// Ids of the newest HUD event and damage message seen.
    last_evt: u64,
    last_dmg: u64,
    last_hud_message: Instant,
    last_answer: Option<Instant>,
    next_slow: Instant,
    state: Value,
    indicators: Value,
    mission: Value,
    map_info: Value,
    /// An endpoint answered like War Thunder's telemetry in the current poll.
    answered: bool,
    /// The vehicle's name from HUD messages (`Tiger E`), for its `type`.
    vehicle_name: Option<(String, String)>,
    kills: u32,
    unknown_logged: usize,
    /// What the words in HUD messages mean, with those of the file at
    /// `phrases_file`, and what that file was when it was read last.
    phrases: Phrases,
    phrases_file: Option<PathBuf>,
    phrases_stamp: Stamp,
    /// The aircraft limits, from the table at `limits_file` (empty when there is
    /// none: Candela comes without).
    limits: Arc<Table>,
    limits_file: Option<PathBuf>,
    /// The size and time of change of the file in use (`None`: there was none),
    /// so a new one is read at the next battle.
    limits_stamp: Stamp,
    /// The table came, went or got what a warning needs: other signals and events are on offer.
    offer_changed: bool,
    /// The overspeed warning's margin (the `overspeed_warning` setting).
    overspeed_warning: f64,
    /// The overspeed state, and the aircraft flown with its margin (the last
    /// document's).
    overspeed: bool,
    flight: Option<(Flight, Option<f64>)>,
    /// The over-G warning's margin (the `overg_warning` setting), its state and
    /// the last document's margin.
    overg_warning: f64,
    overg: bool,
    overg_margin: Option<f64>,
    /// The player was destroyed (a HUD message said so): no overspeed until the
    /// next vehicle, whatever the telemetry shows meanwhile.
    destroyed: bool,
    /// The vehicle the ranges below follow, and the top of each range that grew
    /// past the usual one in it ([`GROWING`]): a jet's engine turns faster and runs
    /// hotter than a propeller plane's.
    grown: (Option<String>, BTreeMap<&'static str, f32>),
}

/// The signals whose range grows with the highest value seen in a vehicle, and the
/// step it grows by.
const GROWING: [(&str, f32); 2] = [("wt.rpm", 1000.0), ("wt.water_temp", 50.0)];

/// What a file was when it was read last (its length and time), `None` when it wasn't
/// there: read again when this changes.
type Stamp = Option<(u64, Option<SystemTime>)>;

fn stamp_of(path: &Path) -> Stamp {
    std::fs::metadata(path).ok().map(|m| (m.len(), m.modified().ok()))
}

impl WarThunderSource {
    /// Builds the source; fails on an unusable `url`.
    pub(crate) fn new(cfg: &WarThunderConfig, processes: Arc<ProcessWatcher>) -> Result<Self, String> {
        let base = cfg.url.trim().trim_end_matches('/').to_string();
        let lower = base.to_ascii_lowercase();
        let host = lower.strip_prefix("http://").unwrap_or_default();
        if host.is_empty() || host.contains(char::is_whitespace) {
            return Err(format!(
                "url: `{}` is not an http:// address such as \"http://127.0.0.1:8111\"",
                cfg.url
            ));
        }
        let mut rules = def::parse_builtin_rules(ID, &signal_rules(), &event_rules())?;
        rules.in_match = Some("/derived/in_match".into());
        rules.detail = Some("/derived/detail".into());
        let core = AdapterCore::new(
            ID.into(),
            NAME.into(),
            RuleEngine::new(rules),
            Duration::MAX,
            None,
            processes,
        );
        let configured_player = cfg
            .player_name
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_string);
        let overspeed_warning = if cfg.check_overspeed().is_ok() { cfg.overspeed_warning } else { OVERSPEED_WARNING };
        let overg_warning = if cfg.check_overg().is_ok() { cfg.overg_warning } else { OVERG_WARNING };
        let mut src = Self {
            base,
            agent: http::agent_without_redirects(REQUEST_TIMEOUT),
            core,
            player: configured_player.clone(),
            configured_player,
            find_player: cfg.find_name_in_logs,
            game_logs: cfg
                .game_logs
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .map(PathBuf::from),
            next_name_search: None,
            name_search_reported: false,
            pattern_specs: cfg.hud_patterns.clone(),
            patterns: Vec::new(),
            phase: Phase::Down,
            hud_ready: false,
            last_evt: 0,
            last_dmg: 0,
            last_hud_message: Instant::now(),
            last_answer: None,
            next_slow: Instant::now(),
            state: Value::Null,
            indicators: Value::Null,
            mission: Value::Null,
            map_info: Value::Null,
            answered: false,
            vehicle_name: None,
            kills: 0,
            unknown_logged: 0,
            phrases: Phrases::default(),
            phrases_file: None,
            phrases_stamp: None,
            limits: Arc::default(),
            limits_file: None,
            limits_stamp: None,
            offer_changed: false,
            grown: (None, BTreeMap::new()),
            overspeed_warning,
            overspeed: false,
            flight: None,
            overg_warning,
            overg: false,
            overg_margin: None,
            destroyed: false,
        };
        if let Err(e) = cfg.check_overspeed() {
            src.core.diag.log(format!("{e}; the warning starts at {:.0} % instead", OVERSPEED_WARNING * 100.0));
        }
        if let Err(e) = cfg.check_overg() {
            src.core.diag.log(format!("{e}; the warning starts at {:.0} % instead", OVERG_WARNING * 100.0));
        }
        if src.player.is_none() {
            src.core.diag.log(if src.find_player {
                "player_name is not set: your name will be read from the game's log once War \
                 Thunder runs; until then kills, hits and deaths are not read from HUD messages"
            } else {
                "player_name is not set, so kills, hits and deaths are not read from HUD messages; \
                 set your in-game name in the War Thunder settings (or let Candela read it from \
                 the game's log files)"
            });
        }
        src.compile_patterns(true);
        Ok(src)
    }

    /// Reads more HUD phrases from `path` (see [`phrases`]), now and whenever it
    /// changes, at the start of a battle.
    pub(crate) fn with_phrases_file(mut self, path: PathBuf) -> Self {
        self.phrases_file = Some(path);
        self.refresh_phrases();
        self
    }

    /// Reads the file of HUD phrases again if it changed (or came or went).
    fn refresh_phrases(&mut self) {
        let Some(path) = &self.phrases_file else { return };
        let stamp = stamp_of(path);
        if stamp == self.phrases_stamp {
            return;
        }
        let (phrases, note) = Phrases::from_file(path);
        self.phrases = phrases;
        self.phrases_stamp = stamp;
        self.core.diag.log(note.unwrap_or_else(|| format!("{} is gone: only the built-in phrases are known", path.display())));
    }

    /// Reads the aircraft limits from `path` (see [`limits`]), now and whenever it
    /// changes, at the start of a battle.
    pub(crate) fn with_limits_file(mut self, path: PathBuf) -> Self {
        self.limits_file = Some(path);
        self.refresh_limits();
        self
    }

    /// Reads the table of aircraft limits again if it changed (or came or went).
    fn refresh_limits(&mut self) {
        let Some(path) = &self.limits_file else { return };
        let stamp = stamp_of(path);
        if stamp == self.limits_stamp {
            return;
        }
        let (table, note) = Table::from_file(path);
        let offered = |t: &Table| (!t.is_empty(), t.with_load() > 0);
        self.offer_changed |= offered(&table) != offered(&self.limits);
        self.limits = Arc::new(table);
        if let Some(note) = note {
            self.core.diag.log(note);
        } else if self.limits_stamp.is_some() {
            self.core.diag.log(format!("{} is gone: no overspeed and over-G warnings", path.display()));
        }
        self.limits_stamp = stamp;
    }

    /// Compiles the `hud_patterns` setting; patterns that use `{player}` wait for the
    /// name. Problems are logged when `report` is set (patterns are compiled again
    /// when the name changes, without repeating them).
    /// Compiles the HUD patterns, at most [`def::MAX_REGEXES`] of them, sharing
    /// [`def::REGEX_BUDGET`] as an adapter's do.
    fn compile_patterns(&mut self, report: bool) {
        self.patterns.clear();
        let share = def::RegexShare::of(self.pattern_specs.len().min(def::MAX_REGEXES));
        for (i, p) in self.pattern_specs.clone().iter().enumerate() {
            let compiled = if i < def::MAX_REGEXES {
                self.compile_pattern(p, share)
            } else {
                Err(format!("at most {} HUD patterns are used", def::MAX_REGEXES))
            };
            match compiled {
                Ok(pattern) => self.patterns.push(pattern),
                Err(e) if report => self.core.diag.log(format!("hud_patterns[{i}] is ignored: {e}")),
                Err(_) => {}
            }
        }
    }

    /// Reads the player's name from the game's log when the setting is empty.
    /// `report` logs a failure (once per game run); success is always logged.
    fn find_player_name(&mut self, now: Instant, report: bool) {
        if self.configured_player.is_some() || !self.find_player {
            return;
        }
        self.next_name_search = Some(now + NAME_SEARCH_INTERVAL);
        let dirs = nick::log_dirs(self.game_logs.as_deref());
        match nick::find(&dirs) {
            Some(name) => {
                if self.player.as_deref() != Some(name.as_str()) {
                    self.core.diag.log(format!(
                        "your name in War Thunder: {name} (read from the game's log; set \
                         player_name to use another)"
                    ));
                    self.player = Some(name);
                    self.compile_patterns(false);
                }
            }
            None if report && self.player.is_none() && !self.name_search_reported => {
                self.name_search_reported = true;
                self.core.diag.log(if dirs.is_empty() {
                    "your name could not be read: War Thunder's log folder (.game_logs in the \
                     game folder) was not found. Set player_name, or game_logs to that folder"
                } else {
                    "your name was not found in War Thunder's log, so kills, hits and deaths are \
                     not read from HUD messages: set player_name"
                });
            }
            None => {}
        }
    }

    fn compile_pattern(&self, p: &crate::HudPattern, share: def::RegexShare) -> Result<HudPattern, String> {
        let event = p.event.trim();
        check_name(event).map_err(|e| format!("event: {e}"))?;
        let mut pattern = p.pattern.clone();
        if pattern.contains("{player}") {
            let player = self
                .player
                .as_deref()
                .ok_or("it uses {player}, which waits for your name (player_name)")?;
            let name = player.split_whitespace().last().unwrap_or(player);
            let name = name.trim_start_matches(|c: char| !c.is_alphanumeric());
            let expanded = format!(r"(?:\S+\s+)?[^\w\s]*{}(?:@\w+)?", regex::escape(name));
            pattern = pattern.replace("{player}", &expanded);
        }
        Ok(HudPattern {
            re: compile_regex(&pattern, "pattern", share)?,
            event: full_name(ID, event),
        })
    }

    fn get(&self, path: &str) -> Result<Value, FetchError> {
        http::get_json(&self.agent, &format!("{}{}", self.base, path))
    }

    /// GETs `path`. An answer like War Thunder's telemetry is returned and counts
    /// as the game answering (`answered`). An HTTP error status, a body that is
    /// not JSON or other JSON is noted in `problems` and read as `null`. Only
    /// transport failures (refused, no answer) are errors.
    fn fetch(&mut self, path: &str, problems: &mut Vec<String>) -> Result<Value, FetchError> {
        match self.get(path) {
            Ok(v) if telemetry(path, &v) => {
                self.answered = true;
                Ok(v)
            }
            Ok(_) => {
                problems.push(format!("{path}: not War Thunder's telemetry"));
                Ok(Value::Null)
            }
            Err(e @ (FetchError::Status(_) | FetchError::BadJson(_))) => {
                problems.push(format!("{path}: {e}"));
                Ok(Value::Null)
            }
            Err(e) => Err(e),
        }
    }

    /// The game answered again after being down: start from the current state,
    /// without replaying old HUD messages. Only War Thunder's own answer at
    /// `/map_info.json` counts as the game.
    fn connected(&mut self, now: Instant, problems: &mut Vec<String>) -> Result<(), Contact> {
        match self.get("/map_info.json") {
            Ok(v) if telemetry("/map_info.json", &v) => self.answered = true,
            Ok(_) => return Err(Contact::Other("/map_info.json answers with other JSON".into())),
            Err(FetchError::Status(s)) => {
                return Err(Contact::Other(format!("/map_info.json answers with HTTP status {s}")));
            }
            Err(FetchError::BadJson(_)) => {
                return Err(Contact::Other("/map_info.json answers with something that isn't JSON".into()));
            }
            Err(e) => return Err(Contact::Fetch(e)),
        }
        self.hud_ready = false;
        self.baseline_hud(problems).map_err(Contact::Fetch)?;
        self.phase = Phase::Menu;
        self.last_answer = Some(now);
        self.next_slow = now;
        self.core.diag.log(format!("connected to {}", self.base));
        // A new game run: the account may have changed.
        self.name_search_reported = false;
        self.find_player_name(now, false);
        Ok(())
    }

    fn disconnected(&mut self) {
        if self.phase != Phase::Down {
            self.core.diag.log("War Thunder stopped answering");
        }
        self.phase = Phase::Down;
        self.hud_ready = false;
        self.state = Value::Null;
        self.indicators = Value::Null;
        self.mission = Value::Null;
        self.map_info = Value::Null;
        self.vehicle_name = None;
        self.kills = 0;
        self.overspeed = false;
        self.flight = None;
        self.overg = false;
        self.overg_margin = None;
        self.destroyed = false;
    }

    /// Moves the HUD cursors to the newest messages without reading them.
    fn baseline_hud(&mut self, problems: &mut Vec<String>) -> Result<(), FetchError> {
        let all = self.fetch("/hudmsg?lastEvt=0&lastDmg=0", problems)?;
        if all.is_object() {
            self.last_evt = max_id(&all, "events");
            self.last_dmg = max_id(&all, "damage");
            self.last_hud_message = Instant::now();
            self.hud_ready = true;
        }
        Ok(())
    }

    /// Message ids normally keep growing while the game runs; if they started
    /// over, follow them (skipping the messages already there).
    fn check_hud_reset(&mut self, problems: &mut Vec<String>) -> Result<(), FetchError> {
        let all = self.fetch("/hudmsg?lastEvt=0&lastDmg=0", problems)?;
        if !all.is_object() {
            return Ok(());
        }
        let (evt, dmg) = (max_id(&all, "events"), max_id(&all, "damage"));
        if evt < self.last_evt || dmg < self.last_dmg {
            self.core.diag.log("HUD message ids started over; following the new ones");
            self.last_evt = evt.min(self.last_evt);
            self.last_dmg = dmg.min(self.last_dmg);
        }
        self.last_hud_message = Instant::now();
        Ok(())
    }

    /// Reads new HUD messages and turns the player's into events.
    fn poll_hud(&mut self, problems: &mut Vec<String>) -> Result<(), FetchError> {
        if !self.hud_ready {
            // Not knowing where the messages stand, read none (never replay old ones).
            return self.baseline_hud(problems);
        }
        let path = format!("/hudmsg?lastEvt={}&lastDmg={}", self.last_evt, self.last_dmg);
        let doc = self.fetch(&path, problems)?;
        let mut messages = Vec::new();
        for (list, cursor) in [("events", self.last_evt), ("damage", self.last_dmg)] {
            let mut newest = cursor;
            for entry in doc.get(list).and_then(Value::as_array).into_iter().flatten() {
                let Some(id) = entry.get("id").and_then(Value::as_u64) else {
                    continue;
                };
                if id <= cursor {
                    continue;
                }
                newest = newest.max(id);
                if let Some(msg) = entry.get("msg").and_then(Value::as_str) {
                    messages.push(msg.to_string());
                }
            }
            if list == "events" {
                self.last_evt = newest;
            } else {
                self.last_dmg = newest;
            }
        }
        if !messages.is_empty() {
            self.last_hud_message = Instant::now();
        }
        for msg in messages {
            self.hud_message(&msg);
        }
        Ok(())
    }

    fn hud_message(&mut self, raw: &str) {
        let msg = hud::clean(raw);
        if msg.is_empty() {
            return;
        }
        if let Some(p) = self.patterns.iter().find(|p| p.re.is_match(&msg)) {
            let ev = Event::new(p.event.clone()).with_text(json::truncate(&msg, 200));
            self.core.diag.trace(format!("HUD \"{msg}\" → {} (your hud_patterns)", ev.name));
            self.count(&ev.name);
            self.core.queue(vec![ev]);
            return;
        }
        let Some(player) = self.player.as_deref() else {
            self.core.diag.trace(format!("HUD \"{msg}\" → not read: your player name is not known yet"));
            return;
        };
        let out = hud::classify(&msg, player, &self.phrases);
        if let (Some(v), Some(t)) = (&out.vehicle, vehicle_type(&self.indicators)) {
            self.vehicle_name = Some((t, v.clone()));
        }
        if out.unknown_phrase && self.unknown_logged < MAX_UNKNOWN_LOGGED {
            self.unknown_logged += 1;
            self.core.diag.log(format!(
                "unrecognised HUD message about you (add its words to {PHRASES_FILE}, or a hud_patterns entry, if it should fire an event): {msg}"
            ));
        } else if out.unknown_phrase {
            self.core.diag.trace(format!("HUD \"{msg}\" → about you, but not recognised"));
        } else if out.events.is_empty() {
            self.core.diag.trace(format!("HUD \"{msg}\" → not about you"));
        }
        let text = json::truncate(&msg, 200);
        let events: Vec<Event> = out
            .events
            .into_iter()
            .map(|e| match e {
                hud::HudEvent::Kill => Event::new("wt.kill").with_value(1.0),
                hud::HudEvent::Hit => Event::new("wt.hit").with_value(1.0),
                hud::HudEvent::HitTaken(severity) => Event::new("wt.hit_taken").with_value(severity),
                hud::HudEvent::Fire => Event::new("wt.fire").with_value(1.0),
                hud::HudEvent::Destroyed => Event::new("wt.destroyed").with_value(1.0),
                hud::HudEvent::Achievement(award) => {
                    return Event::new("wt.achievement").with_text(if award.is_empty() {
                        text.clone()
                    } else {
                        award
                    });
                }
            }
            .with_text(text.clone()))
            .collect();
        if !events.is_empty() {
            let names: Vec<&str> = events.iter().map(|e| e.name.as_str()).collect();
            self.core.diag.trace(format!("HUD \"{msg}\" → {}", names.join(", ")));
        }
        for ev in &events {
            self.count(&ev.name);
        }
        self.core.queue(events);
    }

    /// Counts a kill; a death ends the overspeed and over-G warnings until the
    /// next vehicle.
    fn count(&mut self, event: &str) {
        match event {
            "wt.kill" => self.kills = self.kills.saturating_add(1),
            "wt.destroyed" => self.destroyed = true,
            _ => {}
        }
    }

    /// One poll while the game answers. Endpoints that answer with an error are
    /// noted in `problems` and read as empty.
    fn poll_game(&mut self, now: Instant, problems: &mut Vec<String>) -> Result<(), FetchError> {
        if self.phase != Phase::Match || now >= self.next_slow {
            self.map_info = self.fetch("/map_info.json", problems)?;
            let in_match = self.map_info.get("valid").and_then(Value::as_bool) == Some(true);
            match (self.phase, in_match) {
                (Phase::Match, false) => {
                    self.core.diag.trace(format!("battle over, back in the hangar ({} kills read)", self.kills));
                    self.phase = Phase::Menu;
                    self.state = Value::Null;
                    self.indicators = Value::Null;
                    self.vehicle_name = None;
                }
                (Phase::Menu | Phase::Down, true) => {
                    self.core.diag.trace(match &self.player {
                        Some(p) => format!("battle started; HUD messages about {p} count as yours"),
                        None => "battle started; your player name is not known, so HUD messages can't \
                                 tell your kills from others'"
                            .to_string(),
                    });
                    self.phase = Phase::Match;
                    self.kills = 0;
                    self.refresh_limits();
                    self.refresh_phrases();
                    if self.player.is_none() {
                        self.find_player_name(now, true);
                    }
                    self.check_hud_reset(problems)?;
                }
                (Phase::Menu, false)
                    if self.player.is_none()
                        && self.next_name_search.is_some_and(|t| now >= t) =>
                {
                    self.find_player_name(now, false);
                }
                _ => {}
            }
            if self.phase == Phase::Match {
                let mission = self.fetch("/mission.json", problems)?;
                if !mission.is_null() {
                    self.mission = mission;
                }
            }
            self.next_slow = now + SLOW_REFRESH;
        }
        if self.phase == Phase::Match {
            self.indicators = self.fetch("/indicators", problems)?;
            let army = self.indicators.get("army").and_then(Value::as_str);
            self.state = if army == Some("tank") {
                Value::Null
            } else {
                self.fetch("/state", problems)?
            };
            if now.saturating_duration_since(self.last_hud_message) >= HUD_RESET_CHECK {
                self.check_hud_reset(problems)?;
            }
        }
        self.poll_hud(problems)
    }

    /// The combined document for the rules. It moves the overspeed and over-G
    /// states on.
    fn document(&mut self) -> Value {
        let mut derived = derive(&self.state, &self.indicators);
        derived.insert("in_match".into(), json!(u8::from(self.phase == Phase::Match)));
        derived.insert("kills".into(), json!(self.kills));
        // Between vehicles (respawning, the hangar) a death is over.
        if vehicle_type(&self.indicators).is_none() {
            self.destroyed = false;
        }
        let detail = vehicle_type(&self.indicators).map(|t| match &self.vehicle_name {
            Some((ty, name)) if *ty == t => name.clone(),
            _ => self.limits.get(&t).and_then(|a| a.name.clone()).unwrap_or(t),
        });
        let flying = if self.destroyed { None } else { flight(&self.state, &self.indicators) };
        let margin = flying.as_ref().and_then(|f| overspeed_margin(f, &self.limits));
        let was = self.overspeed;
        self.overspeed = warning_on(was, margin, self.overspeed_warning, OVERSPEED_RELEASE);
        if self.overspeed && !was {
            let f = flying.as_ref().expect("a margin is a flight's");
            let m = margin.unwrap_or(1.0);
            let text = overspeed_text(detail.as_deref().unwrap_or(&f.vehicle), f, &self.limits);
            self.core.diag.trace(format!("overspeed: {text} → wt.overspeed"));
            self.core.queue(vec![Event::new("wt.overspeed").with_value(m.clamp(0.0, 1.0) as f32).with_text(text)]);
        }
        let g_margin = flying.as_ref().and_then(|f| overg_margin(f, &self.limits));
        let was = self.overg;
        self.overg = warning_on(was, g_margin, self.overg_warning, OVERG_RELEASE);
        if self.overg && !was {
            let f = flying.as_ref().expect("a margin is a flight's");
            let m = g_margin.unwrap_or(1.0);
            let text = overg_text(detail.as_deref().unwrap_or(&f.vehicle), f, &self.limits);
            self.core.diag.trace(format!("over-G: {text} → wt.overg"));
            self.core.queue(vec![Event::new("wt.overg").with_value(m.clamp(0.0, 1.0) as f32).with_text(text)]);
        }
        self.flight = flying.map(|f| (f, margin));
        self.overg_margin = g_margin;
        derived.insert("overspeed_margin".into(), json!(margin.unwrap_or(0.0)));
        derived.insert("overspeed".into(), json!(u8::from(self.overspeed)));
        derived.insert("overg_margin".into(), json!(g_margin.unwrap_or(0.0)));
        derived.insert("overg".into(), json!(u8::from(self.overg)));
        if let Some(d) = detail {
            derived.insert("detail".into(), json!(d));
        }
        json!({
            "state": self.state,
            "indicators": self.indicators,
            "mission": self.mission,
            "map_info": self.map_info,
            "derived": derived,
        })
    }

    /// Lets the ranges of [`GROWING`] follow the vehicle: the highest value seen in it,
    /// rounded up to the step, where that lies above the usual range; the usual one
    /// again in the next vehicle. The lists are sent again when a range changes.
    fn grow_ranges(&mut self, values: &[(String, f32)]) {
        let vehicle = vehicle_type(&self.indicators);
        if vehicle != self.grown.0 {
            self.offer_changed |= !self.grown.1.is_empty();
            self.grown = (vehicle, BTreeMap::new());
        }
        if self.grown.0.is_none() {
            return;
        }
        let usual: Vec<SignalDesc> = self.core.signal_descs();
        for (name, step) in GROWING {
            let Some(v) = values.iter().find(|(n, _)| n == name).map(|(_, v)| *v).filter(|v| v.is_finite()) else {
                continue;
            };
            let Some(top) = usual.iter().find(|d| d.name == name).map(|d| d.range[1]) else { continue };
            let now = self.grown.1.get(name).copied().unwrap_or(top);
            if v > now {
                self.grown.1.insert(name, (v / step).ceil() * step);
                self.offer_changed = true;
            }
        }
    }

    /// What the War Thunder page shows besides the values: the aircraft flown
    /// with its limits, speeds, G-load and margins (`aircraft`, while the player
    /// controls one), the overspeed and over-G warnings' margins and where the
    /// limits come from.
    fn info(&self) -> Value {
        let aircraft = self.flight.as_ref().map(|(f, margin)| {
            let mut a = json!({ "type": f.vehicle });
            if let Some((ias, mach)) = f.speeds {
                a["ias"] = json!(ias);
                a["mach"] = json!(mach);
            }
            if let Some(m) = margin {
                a["margin"] = json!(m);
            }
            if let Some(g) = f.g {
                a["g"] = json!(g);
            }
            if let Some(m) = self.overg_margin {
                a["g_margin"] = json!(m);
            }
            if let Some(known) = self.limits.get(&f.vehicle) {
                if let Some(load) = known.load {
                    // At the fuel left now: [pushing (negative), pulling].
                    let (pull, push) = load.g_limits(f.fuel);
                    a["g_limit"] = json!([-push, pull]);
                }
                if let Some(name) = &known.name {
                    a["name"] = json!(name);
                }
                match &known.wing {
                    Wing::Fixed(l) => {
                        a["ias_limit"] = json!(l.ias);
                        a["mach_limit"] = json!(l.mach);
                    }
                    Wing::Swept(list) => {
                        a["sweep"] = json!(list.iter().map(|l| [l.ias, l.mach]).collect::<Vec<_>>());
                    }
                }
            }
            a
        });
        json!({
            "aircraft": aircraft,
            "overspeed": {
                "warning": self.overspeed_warning,
                "release": self.overspeed_warning - OVERSPEED_RELEASE,
                "on": self.overspeed,
            },
            "overg": {
                "warning": self.overg_warning,
                "release": self.overg_warning - OVERG_RELEASE,
                "on": self.overg,
            },
            "limits": {
                "aircraft": self.limits.len(),
                "with_load": self.limits.with_load(),
                "game_version": self.limits.game_version,
                "date": self.limits.date,
                "file": self.limits_file.as_ref().map(|p| p.display().to_string()),
            },
        })
    }
}

impl GameSource for WarThunderSource {
    fn id(&self) -> &str {
        ID
    }

    fn display_name(&self) -> &str {
        NAME
    }

    fn signals(&self) -> Vec<SignalDesc> {
        let mut list = self.core.signal_descs();
        list.retain(|s| self.offers(&s.name));
        for s in &mut list {
            if let Some(top) = self.grown.1.get(s.name.as_str()) {
                s.range[1] = *top;
            }
        }
        list
    }

    fn events(&self) -> Vec<EventDesc> {
        let mut list = self.core.event_descs();
        list.retain(|e| self.offers(&e.name));
        list
    }

    fn poll_interval(&self, last: &GameStatus) -> Duration {
        match (last.running, self.phase) {
            (false, _) | (_, Phase::Down) => DOWN_INTERVAL,
            (true, Phase::Menu) => MENU_INTERVAL,
            (true, Phase::Match) => MATCH_INTERVAL,
        }
    }

    fn poll(&mut self) -> GameUpdate {
        let mut update = self.poll_once();
        update.signals.retain(|(name, _)| self.offers(name));
        self.grow_ranges(&update.signals);
        update.status.info = Some(self.info());
        update
    }

    fn lists_changed(&mut self) -> bool {
        std::mem::take(&mut self.offer_changed)
    }

    fn diagnostics(&self) -> SourceDiagnostics {
        self.core.diag.snapshot()
    }
}

/// The signals and events of the overspeed warning, and those of the over-G warning.
const OVERSPEED_NAMES: [&str; 2] = ["wt.overspeed", "wt.overspeed_margin"];
const OVERG_NAMES: [&str; 2] = ["wt.overg", "wt.overg_margin"];

impl WarThunderSource {
    /// Whether a signal or event is one to offer: a warning's are only with a table
    /// of aircraft limits that has what it needs, as it stays silent without.
    fn offers(&self, name: &str) -> bool {
        (!self.limits.is_empty() || !OVERSPEED_NAMES.contains(&name)) && (self.limits.with_load() > 0 || !OVERG_NAMES.contains(&name))
    }

    /// One poll (see [`GameSource::poll`]).
    fn poll_once(&mut self) -> GameUpdate {
        let now = Instant::now();
        let mut problems = Vec::new();
        self.answered = false;
        if self.phase == Phase::Down {
            match self.connected(now, &mut problems) {
                Ok(()) => {}
                Err(Contact::Fetch(FetchError::Refused)) => {
                    self.core.diag.quiet_error(format!(
                        "War Thunder is not running (nothing answers at {})",
                        self.base
                    ));
                    return self.core.update(false);
                }
                Err(Contact::Other(why)) => {
                    self.core.diag.error(format!(
                        "War Thunder is not running: something answers at {}, but not like the \
                         game's telemetry ({why}). Another program may use the port.",
                        self.base
                    ));
                    return self.core.update(false);
                }
                Err(Contact::Fetch(e)) => {
                    self.core.diag.error(format!("{}: {e}", self.base));
                    return self.core.update(false);
                }
            }
        }
        match self.poll_game(now, &mut problems) {
            Ok(()) if !self.answered => {
                // Every endpoint failed or answered with something else.
                self.disconnected();
                self.core.diag.error(format!(
                    "War Thunder stopped answering like the game's telemetry at {} ({}); it \
                     counts as not running",
                    self.base,
                    problems.join("; ")
                ));
                return self.core.update(false);
            }
            Ok(()) => {
                self.last_answer = Some(now);
                if problems.is_empty() {
                    self.core.diag.clear_error();
                } else {
                    self.core.diag.error(problems.join("; "));
                }
            }
            Err(FetchError::Refused) => {
                self.disconnected();
                self.core.diag.quiet_error(format!(
                    "War Thunder is not running (nothing answers at {})",
                    self.base
                ));
                return self.core.update(false);
            }
            Err(e) => {
                self.core.diag.error(format!("{}: {e}", self.base));
                let silent_for = self
                    .last_answer
                    .map_or(Duration::MAX, |t| now.saturating_duration_since(t));
                if silent_for >= GIVE_UP_AFTER {
                    self.disconnected();
                    return self.core.update(false);
                }
            }
        }
        let doc = self.document();
        self.core.document(&doc, now);
        self.core.update(true)
    }
}

/// Why the first contact with the game failed.
enum Contact {
    /// No answer, or no usable one (refused, timed out).
    Fetch(FetchError),
    /// An answer, but not War Thunder's.
    Other(String),
}

/// Whether `v` is what War Thunder's telemetry answers at `path` (see the
/// module documentation).
fn telemetry(path: &str, v: &Value) -> bool {
    let has = |key: &str, f: fn(&Value) -> bool| v.get(key).is_some_and(f);
    match path.split('?').next().unwrap_or(path) {
        "/map_info.json" | "/indicators" | "/state" => has("valid", Value::is_boolean),
        "/mission.json" => has("status", Value::is_string) || v.get("objectives").is_some(),
        "/hudmsg" => has("events", Value::is_array) || has("damage", Value::is_array),
        _ => v.is_object(),
    }
}

/// The highest `id` in `doc[list]` (0 when there is none).
fn max_id(doc: &Value, list: &str) -> u64 {
    doc.get(list)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| e.get("id").and_then(Value::as_u64))
        .max()
        .unwrap_or(0)
}

/// The vehicle id from `/indicators` (`tankModels/germ_pzkpfw_VI_ausf_e_tiger`
/// gives `germ_pzkpfw_VI_ausf_e_tiger`), while one is controlled.
fn vehicle_type(indicators: &Value) -> Option<String> {
    if indicators.get("valid").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let t = indicators.get("type").and_then(Value::as_str)?.trim();
    let t = t.rsplit('/').next().unwrap_or(t);
    (!t.is_empty() && t != "dummy_plane").then(|| t.to_string())
}

/// A number from a document.
fn num(doc: &Value, key: &str) -> Option<f64> {
    doc.get(key).and_then(json::number)
}

/// An aircraft the player flies, as the telemetry describes it.
struct Flight {
    /// Its name in the telemetry (`mig-21_bis`).
    vehicle: String,
    /// Its indicated airspeed (km/h) and Mach number, while `/state` is valid.
    speeds: Option<(f64, f64)>,
    /// Its load factor (`Ny`, negative pushing) and the fuel left (kg), while
    /// `/state` is valid.
    g: Option<f64>,
    fuel: Option<f64>,
}

/// The aircraft the player controls: `/indicators` valid, its `army` `air` and its
/// `type` not the placeholder of a loading screen. Tanks, ships, the hangar and
/// telemetry that isn't valid have none; nor does an aircraft whose `/state`
/// isn't valid have speeds (helicopters, loading).
fn flight(state: &Value, indicators: &Value) -> Option<Flight> {
    if indicators.get("army").and_then(Value::as_str) != Some("air") {
        return None;
    }
    let vehicle = vehicle_type(indicators)?;
    let valid = state.get("valid").and_then(Value::as_bool) == Some(true);
    let speeds = if valid { num(state, "IAS, km/h").zip(num(state, "M")) } else { None };
    let g = if valid { num(state, "Ny") } else { None };
    let fuel = if valid { num(state, "Mfuel, kg") } else { None };
    Some(Flight { vehicle, speeds, g, fuel })
}

/// How close `f` is to its aircraft's nearer speed limit (see
/// [`limits::Limits::margin`]); `None` without speeds or known limits.
fn overspeed_margin(f: &Flight, table: &Table) -> Option<f64> {
    let limits = table.get(&f.vehicle).and_then(Aircraft::limits)?;
    let (ias, mach) = f.speeds?;
    Some(limits.margin(ias, mach))
}

/// What an overspeed event says: the aircraft and the speed near its limit
/// (`MiG-21bis: 1310 of 1360 km/h`, `MiG-21bis: Mach 2.12 of 2.2`).
fn overspeed_text(name: &str, f: &Flight, table: &Table) -> String {
    let (Some(l), Some((ias, mach))) = (table.get(&f.vehicle).and_then(Aircraft::limits), f.speeds) else {
        return name.to_string();
    };
    if ias / l.ias >= mach / l.mach {
        format!("{name}: {ias:.0} of {:.0} km/h", l.ias)
    } else {
        format!("{name}: Mach {} of {}", mach_number(mach), mach_number(l.mach))
    }
}

/// How close `f`'s load factor is to its aircraft's wings' G limit the way it
/// goes (see [`limits::Load::margin`]); `None` without a load factor or a known
/// load.
fn overg_margin(f: &Flight, table: &Table) -> Option<f64> {
    let load = table.get(&f.vehicle)?.load?;
    Some(load.margin(f.g?, f.fuel))
}

/// What an over-G event says: the aircraft, the load factor and the limit that
/// way (`MiG-21bis: 11.6 of 12.5 G`, `MiG-21bis: -6.6 of -7.1 G`).
fn overg_text(name: &str, f: &Flight, table: &Table) -> String {
    let (Some(load), Some(g)) = (table.get(&f.vehicle).and_then(|a| a.load), f.g) else {
        return name.to_string();
    };
    let (pull, push) = load.g_limits(f.fuel);
    let limit = if g >= 0.0 { pull } else { -push };
    format!("{name}: {g:.1} of {limit:.1} G")
}

/// A Mach number with up to three decimals (`2.205`, `2.21`, `2`).
fn mach_number(m: f64) -> String {
    let s = format!("{m:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A warning's state (overspeed, over-G) after `was`, at `margin`: on from
/// `warning`, off again below `warning - release`, and off without a margin.
fn warning_on(was: bool, margin: Option<f64>, warning: f64, release: f64) -> bool {
    match margin {
        Some(m) if was => m >= warning - release,
        Some(m) => m >= warning,
        None => false,
    }
}

/// Vehicle values published as signals; each is 0 when the current vehicle has
/// no such value (or there is no vehicle), so nothing keeps a stale value.
const VEHICLE_VALUES: &[&str] = &[
    "throttle",
    "rpm",
    "speed",
    "altitude",
    "vertical_speed",
    "fuel",
    "g_load",
    "mach",
    "aoa",
    "gear",
    "flaps",
    "airbrake",
    "oil_temp",
    "water_temp",
    "crew",
    "tank_gear",
];

/// Values computed from `/state` and `/indicators` for the signal rules. Outside a
/// vehicle every vehicle value is 0, so bound effects go quiet in the hangar.
fn derive(state: &Value, indicators: &Value) -> Map<String, Value> {
    let mut d = Map::new();
    for key in VEHICLE_VALUES {
        d.insert((*key).into(), json!(0.0));
    }
    let mut put = |key: &str, v: Option<f64>| {
        if let Some(v) = v.filter(|v| v.is_finite()) {
            d.insert(key.into(), json!(v));
        }
    };
    let vehicle = vehicle_type(indicators);
    put("in_vehicle", Some(f64::from(u8::from(vehicle.is_some()))));
    let Some(vehicle) = vehicle else {
        return d;
    };
    let army = indicators.get("army").and_then(Value::as_str);
    let tank = army == Some("tank");
    let air = state.get("valid").and_then(Value::as_bool) == Some(true) && !tank;
    if tank {
        put("speed", num(indicators, "speed").map(f64::abs));
        put("rpm", num(indicators, "rpm"));
        let total = num(indicators, "crew_total").filter(|t| *t > 0.0);
        let current = num(indicators, "crew_current");
        put("crew_current", current);
        put("crew", total.zip(current).map(|(t, c)| (c / t).clamp(0.0, 1.0)));
        put(
            "tank_gear",
            num(indicators, "gear")
                .zip(num(indicators, "gear_neutral"))
                .map(|(g, n)| g - n),
        );
    } else if air {
        put("speed", num(state, "IAS, km/h"));
        put("altitude", num(state, "H, m"));
        put("vertical_speed", num(state, "Vy, m/s"));
        put("g_load", num(state, "Ny"));
        put("mach", num(state, "M"));
        put("aoa", num(state, "AoA, deg"));
        put("gear", num(state, "gear, %").map(|g| g / 100.0));
        put("flaps", num(state, "flaps, %").map(|f| f / 100.0));
        put("airbrake", num(state, "airbrake, %").map(|a| a / 100.0));
        put("oil_temp", num(state, "oil temp 1, C"));
        put("water_temp", num(state, "water temp 1, C"));
        let fuel = num(state, "Mfuel, kg");
        let full = num(state, "Mfuel0, kg").filter(|f| *f > 0.0);
        let fraction = fuel.zip(full).map(|(f, t)| (f / t).clamp(0.0, 1.0));
        put("fuel", fraction);
        put("fuel_known", fraction.map(|_| 1.0));
        // Engines are numbered: "throttle 1, %", "RPM 2", ...; use the highest.
        let mut throttle: Option<f64> = None;
        let mut rpm: Option<f64> = None;
        if let Some(map) = state.as_object() {
            for (k, v) in map {
                let Some(n) = json::number(v) else { continue };
                if k.starts_with("throttle ") && k.ends_with(", %") {
                    throttle = Some(throttle.map_or(n, |t| t.max(n)));
                } else if k.starts_with("RPM ") && !k.contains(',') {
                    rpm = Some(rpm.map_or(n, |r| r.max(n)));
                }
            }
        }
        put("throttle", throttle.map(|t| t / 100.0).or_else(|| num(indicators, "throttle")));
        put("rpm", rpm.or_else(|| num(indicators, "rpm")));
    } else {
        // An aircraft without a valid /state (helicopters, loading): use the gauges,
        // whose speed is in m/s.
        put("throttle", num(indicators, "throttle"));
        put("rpm", num(indicators, "rpm"));
        put("g_load", num(indicators, "g_meter"));
        put("speed", num(indicators, "speed").map(|ms| ms * 3.6));
    }
    d.insert("vehicle".into(), json!(vehicle));
    if let Some(army) = army {
        d.insert("army".into(), json!(army));
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn indicators_tank(crew: u32) -> Value {
        json!({ "valid": true, "army": "tank", "type": "tankModels/germ_pzkpfw_VI_ausf_e_tiger",
                "speed": -12.5, "rpm": 2100.0, "gear": 4.0, "gear_neutral": 2.0,
                "crew_total": 5.0, "crew_current": crew })
    }

    fn state_air() -> Value {
        json!({ "valid": true, "H, m": 1520, "IAS, km/h": 420, "Vy, m/s": 4.5, "Ny": 2.1, "M": 0.36,
                "AoA, deg": 3.2, "gear, %": 0, "flaps, %": 20, "airbrake, %": 0,
                "Mfuel, kg": 150, "Mfuel0, kg": 300, "throttle 1, %": 100, "throttle 2, %": 110,
                "RPM 1": 2700, "RPM 2": 2750, "RPM throttle 1, %": 100, "oil temp 1, C": 85 })
    }

    #[test]
    fn tank_values() {
        let d = derive(&Value::Null, &indicators_tank(4));
        assert_eq!(d["speed"], 12.5, "reversing is still speed");
        assert_eq!(d["rpm"], 2100.0);
        assert_eq!(d["crew"], 0.8);
        assert_eq!(d["crew_current"], 4.0);
        assert_eq!(d["tank_gear"], 2.0);
        assert_eq!(d["vehicle"], "germ_pzkpfw_VI_ausf_e_tiger");
        assert_eq!(d["in_vehicle"], 1.0);
        assert_eq!(d["altitude"], 0.0, "aircraft values are 0 in a tank");
        assert_eq!(d["fuel"], 0.0);
    }

    #[test]
    fn aircraft_values() {
        let ind = json!({ "valid": true, "army": "air", "type": "bf-109f-4", "throttle": 1.1, "rpm": 2750.0 });
        let d = derive(&state_air(), &ind);
        assert_eq!(d["fuel"], 0.5);
        assert_eq!(d["throttle"], 1.1, "the highest engine, WEP above 1");
        assert_eq!(d["rpm"], 2750.0, "not `RPM throttle 1, %`");
        assert_eq!(d["altitude"], 1520.0);
        assert_eq!(d["speed"], 420.0);
        assert_eq!(d["g_load"], 2.1);
        assert_eq!(d["flaps"], 0.2);
        assert_eq!(d["gear"], 0.0);
        assert_eq!(d["oil_temp"], 85.0);
        assert_eq!(d["crew"], 0.0, "tank values are 0 in an aircraft");
        assert!(d.get("crew_current").is_none());
    }

    #[test]
    fn aircraft_without_state_use_the_gauges() {
        let ind = json!({ "valid": true, "army": "air", "type": "uh-1c", "throttle": 0.8, "rpm": 6000.0,
                          "g_meter": 1.2, "speed": 50.0 });
        let d = derive(&json!({ "valid": false }), &ind);
        assert_eq!(d["throttle"], 0.8);
        assert_eq!(d["speed"], 180.0);
        assert_eq!(d["g_load"], 1.2);
    }

    #[test]
    fn outside_a_vehicle_everything_is_zero() {
        for ind in [json!({ "valid": false }), json!({ "valid": true, "type": "dummy_plane" }), Value::Null] {
            let d = derive(&Value::Null, &ind);
            assert_eq!(d["in_vehicle"], 0.0);
            assert_eq!(d["throttle"], 0.0);
            assert_eq!(d["fuel"], 0.0);
            assert!(d.get("vehicle").is_none());
        }
    }

    #[test]
    fn vehicle_types() {
        assert_eq!(vehicle_type(&indicators_tank(5)).as_deref(), Some("germ_pzkpfw_VI_ausf_e_tiger"));
        assert_eq!(vehicle_type(&json!({ "valid": true, "type": "p-51d-5" })).as_deref(), Some("p-51d-5"));
        assert_eq!(vehicle_type(&json!({ "valid": false, "type": "p-51d-5" })), None);
        assert_eq!(vehicle_type(&json!({ "valid": true, "type": "dummy_plane" })), None);
    }

    #[test]
    fn hud_ids() {
        let doc = json!({ "events": [], "damage": [ { "id": 7 }, { "id": 12 }, { "msg": "no id" } ] });
        assert_eq!(max_id(&doc, "damage"), 12);
        assert_eq!(max_id(&doc, "events"), 0);
        assert_eq!(max_id(&Value::Null, "damage"), 0);
    }

    fn source(player: Option<&str>, patterns: Vec<crate::HudPattern>) -> WarThunderSource {
        let cfg = WarThunderConfig {
            player_name: player.map(str::to_string),
            hud_patterns: patterns,
            ..Default::default()
        };
        flying(&cfg)
    }

    /// The source as `cfg` says, with the sample aircraft's limits.
    fn flying(cfg: &WarThunderConfig) -> WarThunderSource {
        let mut s = WarThunderSource::new(cfg, ProcessWatcher::spawn(Duration::from_secs(60))).unwrap();
        s.limits = Arc::new(Table::sample());
        s
    }

    #[test]
    fn bad_urls_are_rejected() {
        let cfg = WarThunderConfig {
            url: "https://127.0.0.1:8111".into(),
            ..Default::default()
        };
        let Err(e) = WarThunderSource::new(&cfg, ProcessWatcher::spawn(Duration::from_secs(60))) else {
            panic!("https must be rejected");
        };
        assert!(e.contains("url"), "{e}");
    }

    #[test]
    fn without_a_player_name_kills_are_not_guessed() {
        let mut s = source(None, Vec::new());
        s.hud_message("Someone (Tiger E) destroyed Other (T-34)");
        assert!(s.core.update(true).events.is_empty());
        assert!(s.diagnostics().log[0].contains("player_name is not set"));
    }

    #[test]
    fn hud_messages_become_events_and_count_kills() {
        let mut s = source(Some("Kampfwurst"), Vec::new());
        s.hud_message("Kampfwurst (Tiger E) destroyed Iwan (T-34-85)");
        s.hud_message("Iwan2 (T-34-85) set afire Kampfwurst (Tiger E)");
        s.hud_message("Kampfwurst (Tiger E) xyzzied Iwan (T-34-85)");
        let names: Vec<String> = s.core.update(true).events.into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["wt.kill", "wt.fire", "wt.hit_taken"]);
        assert_eq!(s.kills, 1);
        assert!(s.diagnostics().log.iter().any(|l| l.contains("unrecognised HUD message")));
    }

    #[test]
    fn user_patterns_come_first() {
        let pats = vec![
            crate::HudPattern { pattern: "^{player} .* vernichtete ".into(), event: "kill".into() },
            crate::HudPattern { pattern: "Engine overheated".into(), event: "overheat".into() },
            crate::HudPattern { pattern: "(".into(), event: "broken".into() },
            crate::HudPattern { pattern: "x".into(), event: "bad name".into() },
        ];
        let mut s = source(Some("Kampfwurst"), pats);
        assert_eq!(s.patterns.len(), 2, "the broken patterns are skipped");
        assert_eq!(s.diagnostics().log.len(), 2);
        s.hud_message("=DACH= ⋇Kampfwurst (Tiger E) vernichtete Iwan (T-34)");
        s.hud_message("Engine overheated");
        let evs = s.core.update(true).events;
        assert_eq!(evs[0].name, "wt.kill");
        assert_eq!(evs[1].name, "wt.overheat");
        assert_eq!(s.kills, 1);
    }

    #[test]
    fn the_players_name_is_read_from_the_game_log() {
        let dir = std::env::temp_dir().join(format!("candela-wt-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = WarThunderConfig {
            game_logs: Some(dir.to_string_lossy().into_owned()),
            find_name_in_logs: true,
            hud_patterns: vec![crate::HudPattern { pattern: "^{player} .* vernichtete ".into(), event: "kill".into() }],
            ..Default::default()
        };
        let mut s = WarThunderSource::new(&cfg, ProcessWatcher::spawn(Duration::from_secs(60))).unwrap();
        assert!(s.patterns.is_empty(), "the {{player}} pattern waits for the name");
        let t = Instant::now();

        // The game has not logged in yet: no name, so no kills at all.
        s.find_player_name(t, true);
        assert!(s.player.is_none());
        assert!(s.diagnostics().log.iter().any(|l| l.contains("not found")));
        s.hud_message("Kampfwurst (Tiger E) destroyed Iwan (T-34-85)");
        assert!(s.core.update(true).events.is_empty());

        // After the login the name is in the log.
        let login = "[I] Kampfwurst[123] successfully passed yuplay authorization, use jwt token x.y.z\n";
        std::fs::write(dir.join("2026_12_08_20_00_00.clog"), nick::encode(login)).unwrap();
        s.find_player_name(t, true);
        assert_eq!(s.player.as_deref(), Some("Kampfwurst"));
        assert_eq!(s.patterns.len(), 1, "the {{player}} pattern works now");
        let log = s.diagnostics().log;
        assert!(log.iter().any(|l| l.contains("Kampfwurst") && l.contains("game's log")));
        assert!(!log.iter().any(|l| l.contains("jwt") || l.contains("x.y.z")), "only the name is kept");
        s.hud_message("Iwan (T-34-85) destroyed Kampfwurst2 (Tiger E)");
        s.hud_message("=DACH= Kampfwurst (Tiger E) destroyed Iwan (T-34-85)");
        s.hud_message("Petrov (IS-2) destroyed Müller (Panther D)");
        s.hud_message("ZSU-23-4V destroyed =DACH= Kampfwurst (Tiger E)");
        let names: Vec<String> = s.core.update(true).events.into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["wt.kill", "wt.destroyed"]);

        // A name in the settings wins; the log is not read.
        let cfg = WarThunderConfig { player_name: Some("Other".into()), ..cfg };
        let mut s = WarThunderSource::new(&cfg, ProcessWatcher::spawn(Duration::from_secs(60))).unwrap();
        s.find_player_name(t, true);
        assert_eq!(s.player.as_deref(), Some("Other"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_game_log_is_only_read_when_the_user_asks() {
        let dir = std::env::temp_dir().join(format!("candela-wt-optin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let login = "[I] Kampfwurst[123] successfully passed yuplay authorization\n";
        std::fs::write(dir.join("2026_12_08_20_00_00.clog"), nick::encode(login)).unwrap();
        let cfg = WarThunderConfig {
            game_logs: Some(dir.to_string_lossy().into_owned()),
            ..Default::default()
        };
        assert!(!cfg.find_name_in_logs, "off by default");
        let mut s = WarThunderSource::new(&cfg, ProcessWatcher::spawn(Duration::from_secs(60))).unwrap();
        s.find_player_name(Instant::now(), true);
        assert_eq!(s.player, None, "the logs are not read");
        assert!(s.diagnostics().log[0].contains("read it from the game's log files"));
        // The old setting, on by default before, no longer turns it on.
        let old: WarThunderConfig = serde_json::from_value(json!({ "find_player_name": true })).unwrap();
        assert!(!old.find_name_in_logs);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_telemetry_shaped_answers_count() {
        assert!(telemetry("/map_info.json", &json!({ "valid": false, "grid_size": [0, 0] })));
        assert!(telemetry("/indicators", &json!({ "valid": true, "type": "p-51d-5" })));
        assert!(telemetry("/mission.json", &json!({ "objectives": null, "status": "running" })));
        assert!(telemetry("/hudmsg?lastEvt=0&lastDmg=0", &json!({ "events": [], "damage": [] })));
        for v in [json!({}), json!({ "valid": "yes" }), json!([1]), json!({ "status": 3 }), Value::Null] {
            assert!(!telemetry("/map_info.json", &v), "{v}");
            assert!(!telemetry("/hudmsg?lastEvt=0", &v), "{v}");
        }
    }

    #[test]
    fn patterns_with_player_need_a_name() {
        let pats = vec![crate::HudPattern { pattern: "{player} x".into(), event: "k".into() }];
        let s = source(None, pats);
        assert!(s.patterns.is_empty());
        assert!(s.diagnostics().log.iter().any(|l| l.contains("{player}")));
    }

    #[test]
    fn the_builtin_rules_parse_and_describe_everything() {
        let s = source(Some("x"), Vec::new());
        let signals = s.signals();
        assert!(signals.iter().all(|d| d.name.starts_with("wt.") && !d.description.is_empty()));
        for name in ["wt.throttle", "wt.rpm", "wt.speed", "wt.altitude", "wt.fuel", "wt.g_load", "wt.gear", "wt.crew"] {
            assert!(signals.iter().any(|d| d.name == name), "{name}");
        }
        let events = s.events();
        for name in [
            "wt.kill", "wt.hit_taken", "wt.crew_lost", "wt.destroyed", "wt.fire", "wt.mission_success",
            "wt.mission_fail", "wt.match_start", "wt.match_end", "wt.low_fuel",
        ] {
            assert!(events.iter().any(|d| d.name == name), "{name}");
        }
        // The events that start a state say which signal lasts while it does.
        let state = |name: &str| events.iter().find(|d| d.name == name).unwrap().state.clone();
        for name in ["wt.overspeed", "wt.overg", "wt.low_fuel", "wt.match_start", "wt.mission_success"] {
            assert_eq!(state(name).as_deref(), Some(name), "{name}");
        }
        for name in ["wt.kill", "wt.hit", "wt.destroyed", "wt.crew_lost"] {
            assert_eq!(state(name), None, "a moment: {name}");
        }
        for name in ["wt.overg", "wt.overg_margin", "wt.overspeed"] {
            assert!(signals.iter().any(|d| d.name == name), "{name}");
        }
    }

    #[test]
    fn without_a_table_of_limits_there_are_no_warnings_to_offer() {
        let mut s = source(Some("x"), Vec::new());
        s.limits = Arc::default();
        assert!(s.signals().iter().all(|d| !d.name.starts_with("wt.over")));
        assert!(s.events().iter().all(|d| !d.name.starts_with("wt.over")));
        assert!(s.events().iter().any(|d| d.name == "wt.kill"));
        s.phase = Phase::Match;
        let (events, on, margin) = fly(&mut s, 2500.0, 3.5);
        assert!(events.iter().all(|e| !e.starts_with("wt.over")), "{events:?}");
        assert_eq!((on, margin), (0.0, 0.0));
        assert_eq!(s.info()["limits"]["aircraft"], 0, "the page shows no warnings");
        assert_eq!(s.core.update(true).status.detail.as_deref(), Some("mig-21_bis"), "its name in the telemetry");
    }

    #[test]
    fn documents_drive_the_rule_events() {
        let mut s = source(Some("x"), Vec::new());
        let t = Instant::now();
        // A tank battle: match start, crew loss, a vehicle change, mission success.
        s.phase = Phase::Menu;
        s.mission = json!({ "status": "running" });
        let step = |s: &mut WarThunderSource, f: &dyn Fn(&mut WarThunderSource)| {
            f(s);
            let doc = s.document();
            s.core.document(&doc, t);
            s.core.update(true).events.into_iter().map(|e| e.name).collect::<Vec<_>>()
        };
        assert!(step(&mut s, &|_| {}).is_empty(), "baseline");
        assert_eq!(step(&mut s, &|s| { s.phase = Phase::Match; s.indicators = indicators_tank(5); }), vec!["wt.match_start"]);
        assert_eq!(step(&mut s, &|s| s.indicators = indicators_tank(3)), vec!["wt.crew_lost"]);
        let mut other = indicators_tank(2);
        other["type"] = json!("tankModels/germ_pzkpfw_II_ausf_c");
        assert!(step(&mut s, &|s| s.indicators = other.clone()).is_empty(), "a new vehicle is a new baseline");
        assert_eq!(step(&mut s, &|s| s.mission = json!({ "status": "success" })), vec!["wt.mission_success"]);
        assert_eq!(step(&mut s, &|s| { s.phase = Phase::Menu; s.indicators = json!({ "valid": false }); }), vec!["wt.match_end"]);
        // Back in the hangar a stale "fail" does not fire.
        assert!(step(&mut s, &|s| s.mission = json!({ "status": "fail" })).is_empty());
    }

    #[test]
    fn low_fuel_fires_once_per_crossing() {
        let mut s = source(Some("x"), Vec::new());
        let t = Instant::now();
        s.phase = Phase::Match;
        s.indicators = json!({ "valid": true, "army": "air", "type": "p-51d-5" });
        let fuel = |s: &mut WarThunderSource, kg: u32| {
            let mut st = state_air();
            st["Mfuel, kg"] = json!(kg);
            s.state = st;
            let doc = s.document();
            s.core.document(&doc, t);
            s.core.update(true).events.into_iter().map(|e| e.name).collect::<Vec<_>>()
        };
        assert!(fuel(&mut s, 100).is_empty());
        assert_eq!(fuel(&mut s, 29), vec!["wt.low_fuel"]);
        assert!(fuel(&mut s, 20).is_empty());
    }

    #[test]
    fn the_ranges_of_rpm_and_engine_temperature_follow_a_jet() {
        let mut s = source(Some("x"), Vec::new());
        let range = |s: &WarThunderSource, n: &str| s.signals().into_iter().find(|d| d.name == n).unwrap().range;
        assert_eq!((range(&s, "wt.rpm"), range(&s, "wt.water_temp")), ([0.0, 3000.0], [0.0, 150.0]));
        s.indicators = json!({ "valid": true, "army": "air", "type": "mig-21_bis" });
        s.grow_ranges(&[("wt.rpm".into(), 2800.0), ("wt.water_temp".into(), 90.0)]);
        assert!(!s.lists_changed(), "within the usual ranges");
        s.grow_ranges(&[("wt.rpm".into(), 8920.0), ("wt.water_temp".into(), 560.0)]);
        assert!(s.lists_changed());
        assert_eq!((range(&s, "wt.rpm"), range(&s, "wt.water_temp")), ([0.0, 9000.0], [0.0, 600.0]));
        s.grow_ranges(&[("wt.rpm".into(), 8500.0), ("wt.water_temp".into(), 610.0)]);
        assert_eq!(range(&s, "wt.water_temp"), [0.0, 650.0], "the highest seen");
        assert_eq!(range(&s, "wt.rpm"), [0.0, 9000.0]);
        // The next vehicle starts with the usual ranges.
        s.lists_changed();
        s.indicators = json!({ "valid": true, "army": "air", "type": "p-51d-5" });
        s.grow_ranges(&[("wt.rpm".into(), 2700.0)]);
        assert!(s.lists_changed());
        assert_eq!((range(&s, "wt.rpm"), range(&s, "wt.water_temp")), ([0.0, 3000.0], [0.0, 150.0]));
        let kills = s.signals().into_iter().find(|d| d.name == "wt.kills").unwrap();
        assert_eq!(kills.description, "Your kills in this battle (needs your in-game name)");
    }

    #[test]
    fn a_tank_has_no_low_fuel() {
        let mut s = source(Some("x"), Vec::new());
        let t = Instant::now();
        s.phase = Phase::Match;
        s.indicators = indicators_tank(5);
        for _ in 0..3 {
            let doc = s.document();
            s.core.document(&doc, t);
            assert!(s.core.update(true).events.iter().all(|e| e.name != "wt.low_fuel"));
        }
        let low = s.core.update(true).signals.into_iter().find(|(n, _)| n == "wt.low_fuel").map(|(_, v)| v);
        assert_eq!(low, Some(0.0), "its state is off for the whole battle");
    }

    #[test]
    fn the_warning_starts_at_its_margin_and_ends_a_little_below() {
        assert!(!warning_on(false, Some(0.949), 0.95, OVERSPEED_RELEASE));
        assert!(warning_on(false, Some(0.95), 0.95, OVERSPEED_RELEASE));
        assert!(warning_on(true, Some(0.94), 0.95, OVERSPEED_RELEASE), "it doesn't flicker just below where it started");
        assert!(warning_on(true, Some(0.921), 0.95, OVERSPEED_RELEASE));
        assert!(!warning_on(true, Some(0.919), 0.95, OVERSPEED_RELEASE), "3 points below it ends");
        assert!(!warning_on(false, Some(0.93), 0.95, OVERSPEED_RELEASE), "and starts again only at 95 %");
        assert!(warning_on(false, Some(1.2), 0.95, OVERSPEED_RELEASE), "past the limit");
        assert!(!warning_on(true, None, 0.95, OVERSPEED_RELEASE), "no margin, no warning");
        assert!(warning_on(false, Some(1.0), 1.0, OVERSPEED_RELEASE) && !warning_on(true, Some(0.969), 1.0, OVERSPEED_RELEASE), "set to 100 %");
    }

    #[test]
    fn a_mig_21_meets_its_airspeed_limit_low_down_and_its_mach_limit_high_up() {
        let table = &Table::sample();
        let mig = |ias: f64, mach: f64| Flight { vehicle: "mig-21_bis".into(), speeds: Some((ias, mach)), g: None, fuel: None };
        // 1,500 m: 1,310 km/h indicated is about Mach 1.15.
        let m = overspeed_margin(&mig(1310.0, 1.15), table).unwrap();
        assert!((m - 1310.0 / 1360.0).abs() < 1e-9, "the airspeed limit is nearer: {m}");
        assert!(warning_on(false, Some(m), OVERSPEED_WARNING, OVERSPEED_RELEASE));
        // 13,500 m: Mach 2.12 is only about 1,050 km/h indicated.
        let m = overspeed_margin(&mig(1050.0, 2.12), table).unwrap();
        assert!((m - 2.12 / 2.2).abs() < 1e-9, "the Mach limit is nearer: {m}");
        assert!(warning_on(false, Some(m), OVERSPEED_WARNING, OVERSPEED_RELEASE));
        // The same airspeed low down is far from both.
        let m = overspeed_margin(&mig(1050.0, 0.92), table).unwrap();
        assert!(!warning_on(false, Some(m), OVERSPEED_WARNING, OVERSPEED_RELEASE), "{m}");
        assert_eq!(overspeed_text("MiG-21bis", &mig(1310.0, 1.15), table), "MiG-21bis: 1310 of 1360 km/h");
        assert_eq!(overspeed_text("MiG-21bis", &mig(1050.0, 2.12), table), "MiG-21bis: Mach 2.12 of 2.2");
    }

    #[test]
    fn only_a_known_aircraft_flown_with_valid_telemetry_has_a_margin() {
        let table = &Table::sample();
        let air = |ty: &str| json!({ "valid": true, "army": "air", "type": ty });
        let fast = json!({ "valid": true, "IAS, km/h": 1350, "M": 1.2 });
        let margin = |state: &Value, ind: &Value| flight(state, ind).and_then(|f| overspeed_margin(&f, table));
        assert!(margin(&fast, &air("mig-21_bis")).is_some());
        assert!(margin(&fast, &air("MiG-21_BIS")).is_some(), "names in any case");
        assert!(flight(&fast, &air("xp-99_prototype")).is_some(), "flown,");
        assert_eq!(margin(&fast, &air("xp-99_prototype")), None, "but limits unknown: no guess");
        assert_eq!(margin(&fast, &air("f_14b")), None, "swing wings: the sweep isn't in the telemetry");
        assert!(flight(&fast, &indicators_tank(5)).is_none(), "tanks");
        assert!(flight(&fast, &json!({ "valid": true, "army": "ship", "type": "us_destroyer" })).is_none());
        assert!(flight(&fast, &json!({ "valid": false, "army": "air", "type": "mig-21_bis" })).is_none(), "hangar");
        assert!(flight(&fast, &air("dummy_plane")).is_none(), "loading");
        assert_eq!(margin(&json!({ "valid": false, "IAS, km/h": 1350, "M": 1.2 }), &air("mig-21_bis")), None);
        assert_eq!(margin(&json!({ "valid": true, "IAS, km/h": 1350 }), &air("mig-21_bis")), None, "no M");
        assert_eq!(margin(&json!({ "valid": true, "M": 1.2 }), &air("mig-21_bis")), None, "no IAS");
        assert_eq!(margin(&Value::Null, &air("mig-21_bis")), None, "no /state");
    }

    /// A MiG-21bis in a battle at `ias` and `mach`: the events, `wt.overspeed`
    /// and `wt.overspeed_margin` of the update.
    fn fly(s: &mut WarThunderSource, ias: f64, mach: f64) -> (Vec<String>, f32, f32) {
        s.indicators = json!({ "valid": true, "army": "air", "type": "mig-21_bis" });
        s.state = json!({ "valid": true, "IAS, km/h": ias, "M": mach, "H, m": 1500 });
        step(s)
    }

    fn step(s: &mut WarThunderSource) -> (Vec<String>, f32, f32) {
        let doc = s.document();
        s.core.document(&doc, Instant::now());
        let u = s.core.update(true);
        let value = |n: &str| u.signals.iter().find(|(k, _)| k == n).map_or(f32::NAN, |(_, v)| *v);
        let (on, margin) = (value("wt.overspeed"), value("wt.overspeed_margin"));
        (u.events.into_iter().map(|e| e.name).collect(), on, margin)
    }

    #[test]
    fn the_overspeed_event_fires_as_the_state_starts() {
        let mut s = source(Some("Kampfwurst"), Vec::new());
        s.phase = Phase::Match;
        s.mission = json!({ "status": "running" });
        let (events, on, margin) = fly(&mut s, 900.0, 0.78);
        assert!(events.is_empty() && on == 0.0, "{events:?}");
        assert!((margin - 900.0 / 1360.0).abs() < 1e-6, "{margin}");
        assert_eq!(s.core.update(true).status.detail.as_deref(), Some("MiG-21bis"), "the table's name");

        let (events, on, _) = fly(&mut s, 1310.0, 1.15);
        assert_eq!((events, on), (vec!["wt.overspeed".to_string()], 1.0));
        let (events, on, _) = fly(&mut s, 1280.0, 1.12);
        assert_eq!((events, on), (vec![], 1.0), "once, and on while it lasts");
        let (events, on, _) = fly(&mut s, 1250.0, 1.09);
        assert_eq!((events, on), (vec![], 0.0), "below 92 % it ends");
        let (events, on, _) = fly(&mut s, 1050.0, 2.12);
        assert_eq!((events, on), (vec!["wt.overspeed".to_string()], 1.0), "high up, at the Mach limit");

        // Shot down: the telemetry may still show an aircraft, but no warning
        // until the next one.
        s.hud_message("Ace (F-4E) shot down Kampfwurst (MiG-21bis)");
        let (events, on, margin) = fly(&mut s, 1310.0, 1.15);
        assert_eq!((events, on, margin), (vec!["wt.destroyed".to_string()], 0.0, 0.0));
        s.indicators = json!({ "valid": true, "army": "air", "type": "dummy_plane" });
        s.state = json!({ "valid": false });
        let (events, on, _) = step(&mut s);
        assert!(events.is_empty() && on == 0.0, "{events:?}");
        let (events, on, _) = fly(&mut s, 1310.0, 1.15);
        assert_eq!((events, on), (vec!["wt.overspeed".to_string()], 1.0), "the next aircraft");

        // Back to the hangar.
        s.phase = Phase::Menu;
        s.indicators = json!({ "valid": false });
        s.state = json!({ "valid": false });
        let (_, on, margin) = step(&mut s);
        assert_eq!((on, margin), (0.0, 0.0));
    }

    #[test]
    fn the_event_says_which_limit_and_carries_the_margin() {
        let mut s = source(Some("x"), Vec::new());
        s.phase = Phase::Match;
        fly(&mut s, 900.0, 0.78);
        s.indicators = json!({ "valid": true, "army": "air", "type": "mig-21_bis" });
        s.state = json!({ "valid": true, "IAS, km/h": 1000.0, "M": 2.15 });
        let doc = s.document();
        s.core.document(&doc, Instant::now());
        let ev = s.core.update(true).events.into_iter().find(|e| e.name == "wt.overspeed").unwrap();
        assert_eq!(ev.text.as_deref(), Some("MiG-21bis: Mach 2.15 of 2.2"));
        assert!((ev.value.unwrap() - (2.15 / 2.2) as f32).abs() < 1e-6);
        // Even past the limit the value is at most 1.
        fly(&mut s, 900.0, 0.78);
        s.state = json!({ "valid": true, "IAS, km/h": 1500.0, "M": 1.3 });
        let doc = s.document();
        s.core.document(&doc, Instant::now());
        let ev = s.core.update(true).events.into_iter().find(|e| e.name == "wt.overspeed").unwrap();
        assert_eq!(ev.value, Some(1.0));
        assert_eq!(ev.text.as_deref(), Some("MiG-21bis: 1500 of 1360 km/h"));
    }

    #[test]
    fn connecting_during_a_dive_warns_at_once() {
        let mut s = source(Some("x"), Vec::new());
        s.phase = Phase::Match;
        let (events, on, _) = fly(&mut s, 1340.0, 1.2);
        assert_eq!((events, on), (vec!["wt.overspeed".to_string()], 1.0), "a state has no baseline");
    }

    #[test]
    fn no_warning_without_known_limits_or_in_tanks() {
        let mut s = source(Some("x"), Vec::new());
        s.phase = Phase::Match;
        for (ind, state) in [
            (json!({ "valid": true, "army": "air", "type": "xp-99_prototype" }), json!({ "valid": true, "IAS, km/h": 2500, "M": 3.5 })),
            (json!({ "valid": true, "army": "air", "type": "f_14b" }), json!({ "valid": true, "IAS, km/h": 2500, "M": 3.5 })),
            (indicators_tank(5), Value::Null),
            (json!({ "valid": true, "army": "air", "type": "mig-21_bis" }), json!({ "valid": false, "IAS, km/h": 2500, "M": 3.5 })),
        ] {
            s.indicators = ind.clone();
            s.state = state;
            let (events, on, margin) = step(&mut s);
            assert!(events.iter().all(|e| e != "wt.overspeed"), "{ind}: {events:?}");
            assert_eq!((on, margin), (0.0, 0.0), "{ind}");
        }
    }

    #[test]
    fn the_page_learns_the_aircraft_and_its_limits() {
        let mut s = source(Some("x"), Vec::new());
        s.phase = Phase::Match;
        let info = s.info();
        assert_eq!(info["aircraft"], Value::Null, "not flying");
        assert_eq!(info["overspeed"]["warning"], 0.95);
        assert!((info["overspeed"]["release"].as_f64().unwrap() - 0.92).abs() < 1e-9);
        assert_eq!(
            info["limits"],
            json!({ "aircraft": 3, "with_load": 2, "game_version": "2.63.0.5", "date": "2026-12-15", "file": null })
        );

        fly(&mut s, 1310.0, 1.15);
        let a = &s.info()["aircraft"];
        assert_eq!(a["type"], "mig-21_bis");
        assert_eq!(a["name"], "MiG-21bis");
        assert_eq!((a["ias_limit"].as_f64(), a["mach_limit"].as_f64()), (Some(1360.0), Some(2.2)));
        assert_eq!((a["ias"].as_f64(), a["mach"].as_f64()), (Some(1310.0), Some(1.15)));
        assert!((a["margin"].as_f64().unwrap() - 1310.0 / 1360.0).abs() < 1e-9);
        assert_eq!(s.info()["overspeed"]["on"], true);

        s.indicators = json!({ "valid": true, "army": "air", "type": "f_14b" });
        step(&mut s);
        let a = &s.info()["aircraft"];
        assert_eq!(a["name"], "F-14B");
        assert_eq!(a["sweep"][0], json!([1000.0, 0.96]));
        assert!(a.get("ias_limit").is_none() && a.get("margin").is_none());

        s.indicators = json!({ "valid": true, "army": "air", "type": "xp-99_prototype" });
        step(&mut s);
        assert_eq!(s.info()["aircraft"], json!({ "type": "xp-99_prototype", "ias": 1310.0, "mach": 1.15 }));

        s.indicators = indicators_tank(5);
        step(&mut s);
        assert_eq!(s.info()["aircraft"], Value::Null, "a tank");
    }

    #[test]
    fn a_margin_out_of_range_falls_back_to_95_percent() {
        for bad in [0.4, 1.01, f64::NAN] {
            let cfg = WarThunderConfig { overspeed_warning: bad, ..Default::default() };
            assert!(cfg.check().is_err(), "{bad}");
            let s = WarThunderSource::new(&cfg, ProcessWatcher::spawn(Duration::from_secs(60))).unwrap();
            assert_eq!(s.overspeed_warning, OVERSPEED_WARNING);
            assert!(s.diagnostics().log.iter().any(|l| l.contains("overspeed_warning")), "{bad}");
        }
        let cfg = WarThunderConfig { overspeed_warning: 0.9, ..Default::default() };
        assert!(cfg.check().is_ok());
        let mut s = flying(&cfg);
        s.phase = Phase::Match;
        fly(&mut s, 800.0, 0.7);
        assert_eq!(fly(&mut s, 1230.0, 1.08).1, 1.0, "90 % of 1360 km/h is 1224");
        assert_eq!(fly(&mut s, 1190.0, 1.05).1, 1.0, "still on above 87 %");
        assert_eq!(fly(&mut s, 1180.0, 1.04).1, 0.0);
    }

    #[test]
    fn a_limits_file_of_ones_own_is_read_at_the_next_battle() {
        let dir = std::env::temp_dir().join(format!("candela-wt-limits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(LIMITS_FILE);
        let _ = std::fs::remove_file(&file);
        let mut s = source(Some("x"), Vec::new()).with_limits_file(file.clone());
        s.phase = Phase::Match;
        assert!(s.limits.get("xp-99_prototype").is_none());
        let newer = r#"{"game_version": "99.0.0.1", "aircraft": {"xp-99_prototype": {"name": "XP-99", "ias": 1000, "mach": 0.95}}}"#;
        std::fs::write(&file, newer).unwrap();
        s.refresh_limits();
        let (_, _, margin) = fly(&mut s, 0.0, 0.0);
        assert_eq!(margin, 0.0);
        s.indicators = json!({ "valid": true, "army": "air", "type": "xp-99_prototype" });
        s.state = json!({ "valid": true, "IAS, km/h": 960, "M": 0.9 });
        let (events, on, _) = step(&mut s);
        assert_eq!((events, on), (vec!["wt.overspeed".to_string()], 1.0));
        assert_eq!(s.info()["limits"]["game_version"], "99.0.0.1");
        assert_eq!(s.info()["limits"]["aircraft"], 1);
        assert_eq!(s.info()["limits"]["file"], file.display().to_string());
        assert!(s.diagnostics().log.iter().any(|l| l.contains("(1 aircraft, War Thunder 99.0.0.1)")));
        let offers = |s: &WarThunderSource, name: &str| {
            (s.signals().iter().any(|d| d.name == name), s.events().iter().any(|d| d.name == name))
        };
        assert!(s.lists_changed() && !s.lists_changed(), "said once");
        assert_eq!((offers(&s, "wt.overspeed"), offers(&s, "wt.overg")), ((true, true), (false, false)), "no wing loads in it");
        // Gone again: none.
        std::fs::remove_file(&file).unwrap();
        s.refresh_limits();
        assert!(s.limits.is_empty() && s.lists_changed());
        assert_eq!(offers(&s, "wt.overspeed"), (false, false));
        assert!(s.diagnostics().log.iter().any(|l| l.contains("is gone")));
        let _ = std::fs::remove_dir(&dir);
    }

    /// `aircraft` in a battle at load factor `g` with `fuel` kg left: the events,
    /// `wt.overg` and `wt.overg_margin` of the update.
    fn pull_in(s: &mut WarThunderSource, aircraft: &str, g: f64, fuel: f64) -> (Vec<String>, f32, f32) {
        s.indicators = json!({ "valid": true, "army": "air", "type": aircraft });
        s.state = json!({ "valid": true, "IAS, km/h": 800, "M": 0.7, "H, m": 3000, "Ny": g, "Mfuel, kg": fuel, "Mfuel0, kg": 2280 });
        let doc = s.document();
        s.core.document(&doc, Instant::now());
        let u = s.core.update(true);
        let value = |n: &str| u.signals.iter().find(|(k, _)| k == n).map_or(f32::NAN, |(_, v)| *v);
        let (on, margin) = (value("wt.overg"), value("wt.overg_margin"));
        (u.events.into_iter().map(|e| e.name).collect(), on, margin)
    }

    fn pull(s: &mut WarThunderSource, g: f64, fuel: f64) -> (Vec<String>, f32, f32) {
        pull_in(s, "mig-21_bis", g, fuel)
    }

    /// The MiG-21bis's G limits, pulling and pushing, with `fuel` kg left.
    fn mig_g(fuel: f64) -> (f64, f64) {
        let w = (6000.0 + fuel) * 9.806_65;
        (2.0 * 470_000.0 / w, 2.0 * 265_000.0 / w)
    }

    #[test]
    fn the_over_g_warning_starts_near_the_wings_limit_either_way() {
        let mut s = source(Some("Kampfwurst"), Vec::new());
        s.phase = Phase::Match;
        let (pull_lim, push_lim) = mig_g(1500.0);
        assert!((pull_lim - 12.780).abs() < 0.01 && (push_lim - 7.206).abs() < 0.01, "{pull_lim} {push_lim}");
        let (events, on, margin) = pull(&mut s, 6.0, 1500.0);
        assert!(events.is_empty() && on == 0.0, "{events:?}");
        assert!((f64::from(margin) - 6.0 / pull_lim).abs() < 1e-5, "{margin}");
        // 90 %: on, once; it lasts down to 87 %.
        let (events, on, _) = pull(&mut s, 0.91 * pull_lim, 1500.0);
        assert_eq!((events, on), (vec!["wt.overg".to_string()], 1.0));
        let (events, on, _) = pull(&mut s, 0.88 * pull_lim, 1500.0);
        assert_eq!((events, on), (vec![], 1.0), "once, and on while it lasts");
        let (events, on, _) = pull(&mut s, 0.86 * pull_lim, 1500.0);
        assert_eq!((events, on), (vec![], 0.0), "below 87 % it ends");
        // Pushing: against the negative limit.
        let (events, on, margin) = pull(&mut s, -0.95 * push_lim, 1500.0);
        assert_eq!((events, on), (vec!["wt.overg".to_string()], 1.0), "pushing");
        assert!((margin - 0.95).abs() < 1e-5);
        pull(&mut s, 1.0, 1500.0);
        // With full tanks the same G is nearer the limit than with little fuel.
        let (_, _, heavy) = pull(&mut s, 9.0, 3500.0);
        let (_, _, light) = pull(&mut s, 9.0, 300.0);
        assert!(heavy > 0.89 && light < 0.7, "{heavy} {light}");
        // Overspeed knows nothing of it.
        assert_eq!(s.core.update(true).signals.iter().find(|(k, _)| k == "wt.overspeed").map(|(_, v)| *v), Some(0.0));
    }

    #[test]
    fn the_over_g_event_says_the_load_and_the_limit() {
        let mut s = source(Some("x"), Vec::new());
        s.phase = Phase::Match;
        pull(&mut s, 1.0, 1500.0);
        let (pull_lim, push_lim) = mig_g(1500.0);
        s.state = json!({ "valid": true, "Ny": 0.93 * pull_lim, "Mfuel, kg": 1500 });
        let doc = s.document();
        s.core.document(&doc, Instant::now());
        let ev = s.core.update(true).events.into_iter().find(|e| e.name == "wt.overg").unwrap();
        assert_eq!(ev.text.as_deref(), Some("MiG-21bis: 11.9 of 12.8 G"));
        assert!((ev.value.unwrap() - 0.93).abs() < 1e-5);
        pull(&mut s, 1.0, 1500.0);
        s.state = json!({ "valid": true, "Ny": -1.2 * push_lim, "Mfuel, kg": 1500 });
        let doc = s.document();
        s.core.document(&doc, Instant::now());
        let ev = s.core.update(true).events.into_iter().find(|e| e.name == "wt.overg").unwrap();
        assert_eq!(ev.text.as_deref(), Some("MiG-21bis: -8.6 of -7.2 G"));
        assert_eq!(ev.value, Some(1.0), "at most 1 past the limit");
    }

    #[test]
    fn no_over_g_warning_without_a_known_load_in_tanks_or_after_being_shot_down() {
        let mut s = source(Some("Kampfwurst"), Vec::new());
        s.phase = Phase::Match;
        let (events, on, margin) = pull_in(&mut s, "xp-99_prototype", 15.0, 500.0);
        assert!(events.is_empty() && (on, margin) == (0.0, 0.0), "unknown: no guess");
        // A swing wing: the weakest position's limit, so it is warned too.
        let (events, on, _) = pull_in(&mut s, "f_14b", 11.5, 2000.0);
        assert_eq!((events, on), (vec!["wt.overg".to_string()], 1.0), "F-14B");
        pull_in(&mut s, "f_14b", 1.0, 2000.0);
        for (ind, state) in [
            (indicators_tank(5), Value::Null),
            (json!({ "valid": true, "army": "air", "type": "mig-21_bis" }), json!({ "valid": false, "Ny": 14.0, "Mfuel, kg": 100 })),
            (json!({ "valid": true, "army": "air", "type": "mig-21_bis" }), json!({ "valid": true, "Mfuel, kg": 100 })),
        ] {
            s.indicators = ind.clone();
            s.state = state;
            let doc = s.document();
            s.core.document(&doc, Instant::now());
            let u = s.core.update(true);
            assert!(u.events.iter().all(|e| e.name != "wt.overg"), "{ind}");
            assert!(u.signals.iter().any(|(k, v)| k == "wt.overg" && *v == 0.0), "{ind}");
        }
        // Shot down: no warning until the next aircraft.
        s.hud_message("Ace (F-4E) shot down Kampfwurst (MiG-21bis)");
        let (events, on, margin) = pull(&mut s, 13.0, 1500.0);
        assert_eq!((events, on, margin), (vec!["wt.destroyed".to_string()], 0.0, 0.0));
        s.indicators = json!({ "valid": true, "army": "air", "type": "dummy_plane" });
        s.state = json!({ "valid": false });
        s.document();
        let (events, on, _) = pull(&mut s, 13.0, 1500.0);
        assert_eq!((events, on), (vec!["wt.overg".to_string()], 1.0), "the next aircraft");
        // The game stops: the state goes with it.
        s.disconnected();
        assert!(!s.overg);
    }

    #[test]
    fn the_page_learns_the_g_load_and_its_limits() {
        let mut s = source(Some("x"), Vec::new());
        s.phase = Phase::Match;
        assert_eq!(s.info()["overg"], json!({ "warning": 0.9, "release": 0.9 - OVERG_RELEASE, "on": false }));
        assert_eq!(s.info()["limits"]["with_load"], 2);
        pull(&mut s, 12.0, 1500.0);
        let a = &s.info()["aircraft"];
        let (pull_lim, push_lim) = mig_g(1500.0);
        assert_eq!(a["g"], 12.0);
        assert!((a["g_limit"][1].as_f64().unwrap() - pull_lim).abs() < 1e-9);
        assert!((a["g_limit"][0].as_f64().unwrap() + push_lim).abs() < 1e-9);
        assert!((a["g_margin"].as_f64().unwrap() - 12.0 / pull_lim).abs() < 1e-9);
        assert_eq!(s.info()["overg"]["on"], true);
    }

    #[test]
    fn an_over_g_margin_out_of_range_falls_back_to_90_percent() {
        for bad in [0.4, 1.01, f64::NAN] {
            let cfg = WarThunderConfig { overg_warning: bad, ..Default::default() };
            assert!(cfg.check().is_err(), "{bad}");
            let s = WarThunderSource::new(&cfg, ProcessWatcher::spawn(Duration::from_secs(60))).unwrap();
            assert_eq!((s.overg_warning, s.overspeed_warning), (OVERG_WARNING, OVERSPEED_WARNING));
            assert!(s.diagnostics().log.iter().any(|l| l.contains("overg_warning")), "{bad}");
        }
        let cfg = WarThunderConfig { overg_warning: 0.75, ..Default::default() };
        let mut s = flying(&cfg);
        s.phase = Phase::Match;
        let (pull_lim, _) = mig_g(1500.0);
        assert_eq!(pull(&mut s, 0.76 * pull_lim, 1500.0).1, 1.0, "set to 75 %");
        assert_eq!(pull(&mut s, 0.73 * pull_lim, 1500.0).1, 1.0);
        assert_eq!(pull(&mut s, 0.71 * pull_lim, 1500.0).1, 0.0);
    }
}
