//! Game integrations: the built-in War Thunder integration and user adapters
//! (`adapters/*.json` next to the configuration file).
//!
//! Every integration is a [`GameSource`]: the service polls each one on its own
//! thread, publishes its values as signals and its events to the reactions.
//! Signal and event names are prefixed with the integration's id (`wt.throttle`,
//! `cs2.kill`).
//!
//! Candela only reads what games publish themselves: official local APIs and
//! telemetry servers, game-state-integration pushes, log and status files, the files
//! some games keep their key bindings in ([`keys`]), and the user's own scripts. It
//! never reads game memory, never injects anything into a game process and never
//! modifies game files.
//!
//! [`chroma`] takes the lighting of games that support a maker's lighting SDK (Razer
//! Chroma, Logitech, Corsair, Alienware), through Razer's REST API or Candela's stand-ins for
//! the makers' libraries. Games load those libraries themselves, by name, when the
//! user has installed them; they then run inside them. [`corsair`] is what the service
//! answers games that talk to Corsair's iCUE; nothing of it runs inside a game.
//!
//! # Adapters
//!
//! A user adapter is a JSON file describing where data comes from (`type`:
//! `http_poll`, `http_push`, `udp_json`, `udp_binary`, `file` or `script`) and how
//! documents become signals and events. [`load`] reads the folder ([`plan`] and
//! [`Plan::build`] when only what changed should start again),
//! [`validate_adapter`] checks one definition, and [`adapter_templates`] gives
//! working examples. The file format, rule semantics, the script line protocol
//! and the push token rules are described in `docs/develop/games/adapter-reference.md`,
//! the routes in `docs/develop/api/adapters.md`.
//!
//! Adapters run locally with the user's rights: there is no sandbox and no
//! signature check, so only add adapters (and scripts) you trust. While Candela
//! has administrator rights, script adapters don't start their program, which
//! would get those rights too: their files are in a folder any program of the
//! user can change.
//!
//! # Layout
//!
//! - `def`: parsing and checking adapter files, with precise messages.
//! - `rules`: the pure mapping and rules engine (JSON Pointers, scale and offset,
//!   triggers, cooldowns, baselines).
//! - `core`: what every adapter source shares (status, staleness, line protocol).
//! - `sources`: the transports.
//! - `wt`: War Thunder, on the same rules engine plus a HUD message reader.
//! - [`keys`]: a game's key bindings, read from the game's own file (only read).
//! - [`files`]: reading and writing the adapters folder without following links
//!   while Candela has administrator rights; `tokens`: generated push tokens.
//! - [`ProcessWatcher`] and [`PushRegistry`]: shared services; [`TimeWindow`]:
//!   time-of-day auto-profile rules.

pub mod aura;
pub mod chroma;
mod appinfo;
pub mod companions;
pub mod corsair;
mod binary;
pub mod conditions;
mod core;
mod def;
mod diag;
pub mod files;
mod http;
mod json;
pub mod gamesense;
mod pipboy;
mod process;
mod prepare;
mod push;
mod rules;
mod schedule;
mod signs;
mod sources;
pub mod installed;
pub mod keys;
pub mod library;
pub mod maker_games;
mod templates;
mod tokens;
mod wt;

pub use process::{Named, ProcessWatcher, normalize as program_key};
#[cfg(windows)]
pub use process::{Listed, all_processes, pids_of};

/// The built-in War Thunder integration: its adapter id (the start of its signals
/// and events, `wt.`), name, program and Steam app id. It is an optional module
/// of the daemon's: nothing of it runs until that is installed.
pub const WAR_THUNDER_ID: &str = wt::ID;
pub const WAR_THUNDER_NAME: &str = wt::NAME;
pub const WAR_THUNDER_PROCESS: &str = wt::PROCESS;
pub const WAR_THUNDER_STEAM_APP: u32 = wt::STEAM_APP;
/// The file next to the configuration file that holds War Thunder aircraft
/// limits, which Candela doesn't come with (see the `wt` module).
pub const WAR_THUNDER_LIMITS_FILE: &str = wt::LIMITS_FILE;
/// The file beside it with more of the words the game's messages use.
pub const WAR_THUNDER_PHRASES_FILE: &str = wt::PHRASES_FILE;
pub use push::{PUSH_INBOX_LIMIT, PushError, PushInbox, PushRegistry};
pub use conditions::{Moment, PluggedDevice};
pub use schedule::{LocalTime, TimeWindow};

use candela_core::GameSource;

/// Whether script adapters start their program: not while Candela has
/// administrator rights, since a program named in the user's settings folder
/// would get them too (the adapter says why instead).
pub fn scripts_start() -> bool {
    !sources::rights::elevated()
}
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Largest adapter file read, in bytes.
const MAX_ADAPTER_FILE: u64 = 1 << 20;

fn d_true() -> bool {
    true
}
fn d_wt_url() -> String {
    "http://127.0.0.1:8111".into()
}
fn d_overspeed_warning() -> f64 {
    wt::OVERSPEED_WARNING
}
fn d_overg_warning() -> f64 {
    wt::OVERG_WARNING
}

/// What finds game `id` on this PC (see [`installed`]): its program and Steam app
/// id, and for War Thunder the Gaijin launcher's folders too.
pub fn game_hints(id: &str, process: Option<&str>, steam_app: Option<u32>) -> installed::GameHints {
    installed::GameHints {
        process: process.map(str::to_string),
        steam_app,
        folders: if id == wt::ID { wt::nick::own_folders() } else { Vec::new() },
    }
}

/// Settings for all game integrations (the `games` section of the configuration).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GamesConfig {
    /// The built-in War Thunder integration.
    #[serde(default)]
    pub war_thunder: WarThunderConfig,
    /// Load user adapters from the adapters folder.
    #[serde(default = "d_true")]
    pub adapters: bool,
    /// Profiles to switch to while a game runs (or at certain times). The first
    /// enabled rule that applies chooses the profile; every rule that applies
    /// pauses its devices.
    #[serde(default)]
    pub auto_profiles: Vec<AutoProfileRule>,
    /// Games and apps that support Razer Chroma, and the apps no source's lighting
    /// is taken from.
    #[serde(default)]
    pub chroma: chroma::ChromaConfig,
    /// Games that support Logitech's LED SDK.
    #[serde(default)]
    pub logitech: chroma::SourceConfig,
    /// Games that support Corsair's iCUE SDK.
    #[serde(default)]
    pub corsair: chroma::SourceConfig,
    /// Games that support Alienware's LightFX.
    #[serde(default)]
    pub lightfx: chroma::SourceConfig,
    /// Games that support SteelSeries' GameSense.
    #[serde(default)]
    pub steelseries: chroma::SourceConfig,
    /// Games that support ASUS' Aura Ready Game SDK.
    #[serde(default)]
    pub asus: chroma::SourceConfig,
    /// Which of those wins when a game supports several.
    #[serde(default)]
    pub lighting: chroma::LightingConfig,
    /// Programs to start when a game starts. They stay on this PC: never in an
    /// exported setup, and paired computers don't see them.
    #[serde(default)]
    pub companions: Vec<companions::CompanionRule>,
}

impl GamesConfig {
    /// The settings of the games' lighting SDKs.
    pub fn game_lighting(&self) -> chroma::GameLighting {
        chroma::GameLighting {
            chroma: self.chroma.clone(),
            logitech: self.logitech,
            corsair: self.corsair,
            lightfx: self.lightfx,
            steelseries: self.steelseries,
            asus: self.asus,
            lighting: self.lighting.clone(),
        }
    }

    /// Puts other settings of the games' lighting SDKs in place.
    pub fn set_game_lighting(&mut self, to: chroma::GameLighting) {
        let chroma::GameLighting { chroma, logitech, corsair, lightfx, steelseries, asus, lighting } = to;
        *self = Self { chroma, logitech, corsair, lightfx, steelseries, asus, lighting, ..std::mem::take(self) };
    }
}

impl Default for GamesConfig {
    fn default() -> Self {
        Self {
            war_thunder: WarThunderConfig::default(),
            adapters: true,
            auto_profiles: Vec::new(),
            chroma: Default::default(),
            logitech: Default::default(),
            corsair: Default::default(),
            lightfx: Default::default(),
            steelseries: Default::default(),
            asus: Default::default(),
            lighting: Default::default(),
            companions: Vec::new(),
        }
    }
}

/// War Thunder's local telemetry server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WarThunderConfig {
    /// Read War Thunder's telemetry.
    #[serde(default = "d_true")]
    pub enabled: bool,
    /// The telemetry server, `http://127.0.0.1:8111` unless the game was set up
    /// differently.
    #[serde(default = "d_wt_url")]
    pub url: String,
    /// Your in-game name; needed to tell your kills from other players' in HUD
    /// messages. When empty and `find_name_in_logs` is on, it is read from the
    /// game's log.
    #[serde(default)]
    pub player_name: Option<String>,
    /// When `player_name` is empty, read the name from the game's own log files
    /// (`.game_logs` in the game folder). Off unless the user turns it on: the
    /// logs are the user's files. Only the name is taken from them. (It replaces
    /// `find_player_name`, which was on by default and is no longer read.)
    #[serde(default)]
    pub find_name_in_logs: bool,
    /// The game's `.game_logs` folder, when it is not found in the usual install
    /// places (the Gaijin launcher's folder and the Steam libraries).
    #[serde(default)]
    pub game_logs: Option<String>,
    /// Extra HUD message patterns, checked before the built-in reading of
    /// messages. For game languages or messages Candela does not know yet.
    #[serde(default)]
    pub hud_patterns: Vec<HudPattern>,
    /// Where the overspeed warning (`wt.overspeed`) starts, as a fraction of the
    /// aircraft's nearer speed limit (its airspeed or its Mach limit): 0.95 warns
    /// at 95 % of it. It ends again 3 points lower (92 %), so it doesn't flicker.
    /// From 0.5 to 1.
    #[serde(default = "d_overspeed_warning")]
    pub overspeed_warning: f64,
    /// Where the over-G warning (`wt.overg`) starts, as a fraction of the G the
    /// aircraft's wings take the way the load goes (pulling or pushing): 0.9
    /// warns at 90 % of it. It ends again 3 points lower (87 %). From 0.5 to 1.
    #[serde(default = "d_overg_warning")]
    pub overg_warning: f64,
}

impl Default for WarThunderConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            url: d_wt_url(),
            player_name: None,
            find_name_in_logs: false,
            game_logs: None,
            hud_patterns: Vec::new(),
            overspeed_warning: d_overspeed_warning(),
            overg_warning: d_overg_warning(),
        }
    }
}

impl WarThunderConfig {
    /// What is wrong with the settings that the website can change, if
    /// anything: the overspeed and over-G warnings' margins.
    pub fn check(&self) -> Result<(), String> {
        self.check_overspeed()?;
        self.check_overg()
    }

    /// What is wrong with the overspeed warning's margin, if anything.
    pub(crate) fn check_overspeed(&self) -> Result<(), String> {
        let (lo, hi) = wt::OVERSPEED_WARNING_RANGE;
        if !(lo..=hi).contains(&self.overspeed_warning) {
            return Err(format!(
                "overspeed_warning must be from {lo} to {hi} (the warning starts at {:.0} % to {:.0} % of the aircraft's speed limit)",
                lo * 100.0,
                hi * 100.0
            ));
        }
        Ok(())
    }

    /// What is wrong with the over-G warning's margin, if anything.
    pub(crate) fn check_overg(&self) -> Result<(), String> {
        let (lo, hi) = wt::OVERG_WARNING_RANGE;
        if !(lo..=hi).contains(&self.overg_warning) {
            return Err(format!(
                "overg_warning must be from {lo} to {hi} (the warning starts at {:.0} % to {:.0} % of the G the aircraft's wings take)",
                lo * 100.0,
                hi * 100.0
            ));
        }
        Ok(())
    }
}

/// A War Thunder HUD message pattern: a message matching `pattern` fires `event`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HudPattern {
    /// A regular expression matched against each HUD message (zero-width
    /// characters removed, spaces collapsed). `{player}` stands for your name,
    /// with an optional squadron tag before it, e.g. `"^{player} \\(.+\\) vernichtete "`.
    pub pattern: String,
    /// The event to fire, without the `wt.` prefix: `kill`, `destroyed`,
    /// `hit_taken` or a name of your own.
    pub event: String,
}

/// Switch to a profile while something is so (a process runs, it is a certain
/// time, a game fills the screen, the microphone is in use, a device is plugged
/// in), and back when it no longer is. With several conditions, all must hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoProfileRule {
    /// Whether the rule is used.
    #[serde(default = "d_true")]
    pub enabled: bool,
    /// Process name, e.g. `"aces.exe"` (War Thunder). Case-insensitive; `.exe` is
    /// optional. Empty for a rule that only has a `time`.
    #[serde(default)]
    pub process: String,
    /// Profile to activate while the rule applies. In files, a rule with one of the
    /// [`conditions::NEWER`] conditions has it as `switch_to` (see there).
    #[serde(alias = "switch_to")]
    pub profile: String,
    /// Device ids to pause while the rule applies: the device is released to its
    /// hardware mode and gets no I/O at all. Meant for SMBus RAM/GPU lighting
    /// in games whose anti-cheat may object to the kernel driver SMBus access needs.
    #[serde(default)]
    pub pause_devices: Vec<String>,
    /// Only while the local time is in this window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<TimeWindow>,
    /// Only while a game fills the screen, whichever it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fullscreen_game: bool,
    /// Only while a program records from a microphone, whichever it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub microphone: bool,
    /// Only while this device is plugged in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<PluggedDevice>,
    /// Whether `process` is a game (see [`AutoProfileRule::is_game`]): `true` when it
    /// was picked from the games or is known as one, `false` for a program that is
    /// none. Left out (rules from before): it counts as one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<bool>,
}

impl Default for AutoProfileRule {
    /// A rule that is on and has no condition yet.
    fn default() -> Self {
        Self {
            enabled: true,
            process: String::new(),
            profile: String::new(),
            pause_devices: Vec::new(),
            time: None,
            fullscreen_game: false,
            microphone: false,
            device: None,
            game: None,
        }
    }
}

impl AutoProfileRule {
    /// Whether it has any condition at all. (The rule an alert makes has none.)
    pub fn has_condition(&self) -> bool {
        !self.process.trim().is_empty() || self.time.is_some() || self.has_newer_condition()
    }

    /// Whether its program counts as a game while it runs (holding the lighting still,
    /// the game records, waiting with updates): the rule is on, names a program and
    /// switches to a profile, and the program isn't marked as no game.
    pub fn is_game(&self) -> bool {
        self.enabled && !self.process.trim().is_empty() && !self.profile.trim().is_empty() && self.game != Some(false)
    }

    /// Whether it has a condition older versions don't know ([`conditions::NEWER`]).
    pub fn has_newer_condition(&self) -> bool {
        self.fullscreen_game || self.microphone || self.device.is_some()
    }

    /// What is wrong with the rule, if anything: it needs a condition, and its time
    /// and its device must be readable.
    pub fn check(&self) -> Result<(), String> {
        if !self.has_condition() {
            return Err("the process name is empty (give a process, a time or another condition)".into());
        }
        if let Some(w) = &self.time {
            w.check()?;
        }
        if let Some(d) = &self.device {
            d.check()?;
        }
        Ok(())
    }

    /// Whether the rule applies now: enabled, and every condition it has holds.
    pub fn applies(&self, now: &Moment) -> bool {
        let process = self.process.trim();
        self.enabled
            && self.check().is_ok()
            && (process.is_empty() || (now.running)(process))
            && self.time.as_ref().is_none_or(|w| w.contains(now.time))
            && (!self.fullscreen_game || now.fullscreen_game)
            && (!self.microphone || now.microphone)
            && self.device.as_ref().is_none_or(|d| (now.plugged_in)(&d.usb))
    }
}

/// Checks auto-profile rules: `"auto-profile rule 2: ..."` for the first one with
/// a mistake.
pub fn check_auto_profiles(rules: &[AutoProfileRule]) -> Result<(), String> {
    for (i, r) in rules.iter().enumerate() {
        r.check().map_err(|e| format!("auto-profile rule {}: {e}", i + 1))?;
    }
    Ok(())
}

/// Shared services the integrations use.
#[derive(Clone)]
pub struct GameContext {
    /// Folder holding user adapter files (`*.json`).
    pub adapters_dir: PathBuf,
    /// Which processes are running (for adapters with a `process` filter).
    pub processes: Arc<ProcessWatcher>,
    /// Inboxes of `http_push` adapters, filled by `POST /api/adapters/{id}/push`.
    pub push: PushRegistry,
    /// Where Steam is on this PC (asked when a file adapter looks for a game's folder).
    pub steam_roots: fn() -> Vec<PathBuf>,
}

/// One integration as listed on the adapters page.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AdapterInfo {
    /// Id, also the prefix of its signals and events (`"wt"`, or the adapter's `id`).
    pub id: String,
    /// Display name.
    pub name: String,
    /// `"builtin"`, `"http_poll"`, `"http_push"`, `"udp_json"` or `"script"`
    /// (`"unknown"` for a file whose type cannot be read).
    pub kind: String,
    /// Built into Candela (no adapter file).
    pub builtin: bool,
    /// Whether it is switched on.
    pub enabled: bool,
    /// The adapter file, for user adapters.
    pub file: Option<PathBuf>,
    /// Why it could not be loaded (unreadable file, bad JSON, invalid definition,
    /// duplicate id). Adapters with an error have no source.
    pub error: Option<String>,
    /// The game's program (`process`), which finds its icon (see [`installed`]).
    pub process: Option<String>,
    /// The game's Steam app id (`steam_app`), likewise.
    pub steam_app: Option<u32>,
}

/// What [`load`] found.
pub struct Loaded {
    /// One source per enabled, valid integration. The service polls each on its own
    /// thread and drops it to stop it (script adapters kill their process on drop).
    pub sources: Vec<Box<dyn GameSource>>,
    /// Every built-in integration and adapter file, including disabled and broken ones.
    pub adapters: Vec<AdapterInfo>,
    /// Why the adapters folder can't be used, if so.
    pub folder_error: Option<String>,
}

/// Builds every integration: built-ins first, then adapter files in file-name order.
/// Clears `ctx.push` and registers an inbox for each `http_push` adapter.
/// Never fails as a whole: per-adapter problems are reported in [`AdapterInfo::error`].
///
/// Nothing starts here: UDP adapters bind their port and script adapters start
/// their program on their first poll.
pub fn load(cfg: &GamesConfig, ctx: &GameContext) -> Loaded {
    ctx.push.clear();
    let plan = plan(cfg, ctx);
    let adapters = plan.adapters.clone();
    let folder_error = plan.folder_error.clone();
    let sources = plan.build(ctx, |_, _| true).into_iter().map(|b| b.source).collect();
    Loaded {
        sources,
        adapters,
        folder_error,
    }
}

/// Every integration the settings and the adapters folder describe, checked but
/// not built: what [`load`] runs. The service compares the fingerprints with
/// those of the integrations it runs, so saving one adapter starts only that one
/// again.
pub struct Plan {
    /// Every built-in integration and adapter file, including disabled and broken ones.
    pub adapters: Vec<AdapterInfo>,
    /// Why the adapters folder can't be used, if so.
    pub folder_error: Option<String>,
    runnable: Vec<Planned>,
}

/// One integration that would run.
struct Planned {
    id: String,
    fingerprint: u64,
    what: What,
}

enum What {
    WarThunder(Box<wt::WarThunderSource>),
    Adapter(Box<def::AdapterDef>),
}

/// A source built from a [`Plan`].
pub struct Built {
    pub source: Box<dyn GameSource>,
    /// Changes whenever anything the source is built from changes: its settings,
    /// its adapter file (or where it is), its push token.
    pub fingerprint: u64,
}

impl Plan {
    /// The integrations that would run: their ids and fingerprints, in order.
    pub fn runnable(&self) -> Vec<(String, u64)> {
        self.runnable.iter().map(|p| (p.id.clone(), p.fingerprint)).collect()
    }

    /// Builds the sources of the integrations `pick(id, fingerprint)` accepts, in
    /// order, registering an inbox in `ctx.push` for each `http_push` one among
    /// them (and only those). Nothing starts here (see [`load`]).
    pub fn build(self, ctx: &GameContext, pick: impl Fn(&str, u64) -> bool) -> Vec<Built> {
        self.runnable
            .into_iter()
            .filter(|p| pick(&p.id, p.fingerprint))
            .map(|p| Built {
                fingerprint: p.fingerprint,
                source: match p.what {
                    What::WarThunder(src) => src,
                    What::Adapter(def) => sources::build(*def, ctx),
                },
            })
            .collect()
    }
}

/// A fingerprint of these parts.
fn fingerprint(parts: &[&[u8]]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for p in parts {
        p.hash(&mut h);
    }
    h.finish()
}

/// Reads the settings and the adapters folder (see [`Plan`]). Push adapters whose
/// file sets no token get one (see `tokens.rs`). Never fails as a whole:
/// per-adapter problems are reported in [`AdapterInfo::error`].
pub fn plan(cfg: &GamesConfig, ctx: &GameContext) -> Plan {
    let mut plan = Plan {
        adapters: Vec::new(),
        folder_error: None,
        runnable: Vec::new(),
    };
    let wt_cfg = &cfg.war_thunder;
    let mut info = AdapterInfo {
        id: wt::ID.into(),
        name: wt::NAME.into(),
        kind: "builtin".into(),
        builtin: true,
        enabled: wt_cfg.enabled,
        file: None,
        error: None,
        process: Some(wt::PROCESS.into()),
        steam_app: Some(wt::STEAM_APP),
    };
    if wt_cfg.enabled {
        let beside = |file: &str| ctx.adapters_dir.with_file_name(file);
        match wt::WarThunderSource::new(wt_cfg, Arc::clone(&ctx.processes))
            .map(|s| s.with_limits_file(beside(wt::LIMITS_FILE)).with_phrases_file(beside(wt::PHRASES_FILE)))
        {
            Ok(src) => plan.runnable.push(Planned {
                id: wt::ID.into(),
                fingerprint: fingerprint(&[serde_json::to_string(wt_cfg).unwrap_or_default().as_bytes()]),
                what: What::WarThunder(Box::new(src)),
            }),
            Err(e) => info.error = Some(e),
        }
    }
    plan.adapters.push(info);

    if cfg.adapters {
        plan_folder(ctx, &mut plan);
    }
    plan
}

/// Reads every `*.json` file of the adapters folder, in file-name order. A folder that
/// can't be used is told in [`Plan::folder_error`]; the service logs it.
fn plan_folder(ctx: &GameContext, plan: &mut Plan) {
    if let Err(e) = files::check_dir(&ctx.adapters_dir) {
        plan.folder_error = Some(e.to_string());
        return;
    }
    let entries = match std::fs::read_dir(&ctx.adapters_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            plan.folder_error = Some(format!("cannot read the adapters folder {}: {e}", ctx.adapters_dir.display()));
            return;
        }
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| is_adapter_file(p))
        .collect();
    files.sort_by(|a, b| a.file_name().cmp(&b.file_name()));

    // Ids in use, with who uses them; built-in ids are reserved.
    let mut taken: HashMap<String, String> = def::BUILTIN
        .iter()
        .map(|(id, name)| (id.to_string(), format!("the built-in {name} integration")))
        .collect();
    let mut tokens: Option<tokens::Tokens> = None;
    for path in files {
        let (info, read) = read_adapter(&path);
        let (mut info, read) = claim_id(info, read, &mut taken);
        if let Some((mut def, mut print)) = read.filter(|(d, _)| d.enabled) {
            if let def::Transport::HttpPush { token: token @ None } = &mut def.transport {
                let store = tokens.get_or_insert_with(|| tokens::Tokens::load(&ctx.adapters_dir));
                match store.get_or_make(&def.id) {
                    Ok(t) => {
                        print = fingerprint(&[&print.to_le_bytes()[..], t.as_bytes()]);
                        *token = Some(t);
                    }
                    Err(e) => {
                        info.error = Some(e);
                        plan.adapters.push(info);
                        continue;
                    }
                }
            }
            plan.runnable.push(Planned {
                id: def.id.clone(),
                fingerprint: print,
                what: What::Adapter(Box::new(def)),
            });
        }
        plan.adapters.push(info);
    }
    if let Some(mut store) = tokens {
        store.save();
    }
}

/// `*.json`, not hidden, a file.
fn is_adapter_file(p: &Path) -> bool {
    let json = p
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    let hidden = p
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with('.'));
    json && !hidden && p.is_file()
}

/// Reads and checks one adapter file. Even a broken file is described as well as
/// its contents allow (id, name, type, enabled). A valid one comes with the
/// fingerprint of its file (where it is and what it holds).
fn read_adapter(path: &Path) -> (AdapterInfo, Option<(def::AdapterDef, u64)>) {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut info = AdapterInfo {
        id: stem.clone(),
        name: stem.clone(),
        kind: "unknown".into(),
        builtin: false,
        enabled: true,
        file: Some(path.to_path_buf()),
        error: None,
        process: None,
        steam_app: None,
    };
    let text = match files::read_text(path, MAX_ADAPTER_FILE) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
            info.error = Some(e.to_string());
            return (info, None);
        }
        Err(e) => {
            info.error = Some(format!("cannot read the file: {e}"));
            return (info, None);
        }
    };
    let value: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            info.error = Some(format!("not valid JSON: {e}"));
            return (info, None);
        }
    };
    if let Some(id) = value.get("id").and_then(|v| v.as_str())
        && def::check_id(id).is_ok()
    {
        info.id = id.to_string();
    }
    info.name = value
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| info.id.clone());
    if let Some(kind) = value
        .get("type")
        .and_then(|v| v.as_str())
        .and_then(def::Kind::parse)
    {
        info.kind = kind.as_str().into();
    }
    if let Some(enabled) = value.get("enabled").and_then(|v| v.as_bool()) {
        info.enabled = enabled;
    }
    info.process = value
        .get("process")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|p| !p.is_empty() && !p.contains(['/', '\\']))
        .map(str::to_string);
    info.steam_app = value
        .get("steam_app")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0);
    match def::parse(&value, Some(&stem)) {
        Ok(d) => {
            info.id = d.id.clone();
            info.name = d.name.clone();
            info.kind = d.kind.as_str().into();
            info.enabled = d.enabled;
            let print = fingerprint(&[path.as_os_str().as_encoded_bytes(), text.as_bytes()]);
            (info, Some((d, print)))
        }
        Err(e) => {
            info.error = Some(e);
            (info, None)
        }
    }
}

/// Gives the adapter its id, or reports the id as a duplicate (the first file in
/// name order keeps it).
fn claim_id<T>(
    mut info: AdapterInfo,
    def: Option<T>,
    taken: &mut HashMap<String, String>,
) -> (AdapterInfo, Option<T>) {
    let file = info
        .file
        .as_ref()
        .and_then(|f| f.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let Some(owner) = taken.get(&info.id) {
        if info.error.is_none() {
            info.error = Some(format!(
                "duplicate id `{}`: {owner} uses it already; give this adapter another id",
                info.id
            ));
        }
        return (info, None);
    }
    taken.insert(info.id.clone(), file);
    (info, def)
}

/// Checks an adapter definition (the JSON contents of one adapter file).
/// Returns its id, or a message saying what is wrong.
pub fn validate_adapter(def: &serde_json::Value) -> Result<String, String> {
    def::parse(def, None).map(|d| d.id)
}

/// Example adapter definitions for the website's "new adapter" menu, one per type.
pub fn adapter_templates() -> Vec<serde_json::Value> {
    templates::templates()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    /// A fresh, empty folder in the system's temporary directory.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "candela-games-{name}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, file: &str, text: &str) {
            std::fs::write(self.0.join(file), text).unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ctx(dir: &Path) -> GameContext {
        GameContext {
            adapters_dir: dir.to_path_buf(),
            processes: ProcessWatcher::spawn(Duration::from_secs(60)),
            push: PushRegistry::new(),
            steam_roots: Vec::new,
        }
    }

    fn no_wt() -> GamesConfig {
        GamesConfig {
            war_thunder: WarThunderConfig {
                enabled: false,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn a_missing_folder_is_not_an_error() {
        let c = ctx(Path::new("/surely/not/an/existing/candela/folder"));
        let loaded = load(&GamesConfig::default(), &c);
        assert_eq!(loaded.adapters.len(), 1);
        assert_eq!(loaded.adapters[0].id, "wt");
        assert_eq!(loaded.adapters[0].kind, "builtin");
        assert!(loaded.adapters[0].builtin && loaded.adapters[0].enabled);
        assert_eq!(loaded.sources.len(), 1);
        assert_eq!(loaded.sources[0].id(), "wt");
    }

    #[test]
    fn disabled_war_thunder_is_listed_without_a_source() {
        let c = ctx(Path::new("/surely/not/there"));
        let loaded = load(&no_wt(), &c);
        assert_eq!(loaded.adapters.len(), 1);
        assert!(!loaded.adapters[0].enabled);
        assert!(loaded.sources.is_empty());
    }

    #[test]
    fn files_load_in_name_order_with_errors_listed() {
        let dir = TempDir::new("order");
        dir.write("b_push.json", r#"{ "type": "http_push", "token": "t" }"#);
        dir.write("a_poll.json", r#"{ "id": "alpha", "name": "Alpha", "type": "http_poll", "url": "http://127.0.0.1:9/" }"#);
        dir.write("c_bad.json", "{ not json");
        dir.write("d_invalid.json", r#"{ "type": "http_poll", "name": "Broken" }"#);
        dir.write("e_off.json", r#"{ "type": "udp_json", "bind": "127.0.0.1:4999", "enabled": false }"#);
        dir.write("f_dup.json", r#"{ "id": "alpha", "type": "http_push" }"#);
        dir.write("g_wt.json", r#"{ "id": "wt", "type": "http_push" }"#);
        dir.write("Bad Name.json", r#"{ "type": "http_push" }"#);
        dir.write(".hidden.json", r#"{ "type": "http_push" }"#);
        dir.write("notes.txt", "ignored");
        std::fs::create_dir_all(dir.0.join("sub.json")).unwrap();
        let c = ctx(&dir.0);
        c.push.register("stale", None);
        let loaded = load(&GamesConfig::default(), &c);
        let ids: Vec<&str> = loaded.adapters.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec!["wt", "Bad Name", "alpha", "b_push", "c_bad", "d_invalid", "e_off", "alpha", "wt"]);
        let by_file = |f: &str| {
            loaded
                .adapters
                .iter()
                .find(|a| a.file.as_ref().is_some_and(|p| p.ends_with(f)))
                .unwrap()
        };
        assert!(by_file("Bad Name.json").error.as_ref().unwrap().contains("file name"));
        let alpha = by_file("a_poll.json");
        assert_eq!((alpha.name.as_str(), alpha.kind.as_str(), alpha.error.as_ref()), ("Alpha", "http_poll", None));
        assert_eq!(by_file("b_push.json").kind, "http_push");
        let bad = by_file("c_bad.json");
        assert!(bad.error.as_ref().unwrap().starts_with("not valid JSON"), "{bad:?}");
        assert_eq!(bad.kind, "unknown");
        let invalid = by_file("d_invalid.json");
        assert!(invalid.error.as_ref().unwrap().contains("`url` is missing"));
        assert_eq!((invalid.name.as_str(), invalid.kind.as_str()), ("Broken", "http_poll"));
        let off = by_file("e_off.json");
        assert!(!off.enabled && off.error.is_none());
        assert!(by_file("f_dup.json").error.as_ref().unwrap().contains("duplicate id `alpha`"));
        assert!(by_file("g_wt.json").error.as_ref().unwrap().contains("War Thunder"));
        // Sources: War Thunder, alpha and b_push (the others are broken, disabled or duplicates).
        let sources: Vec<&str> = loaded.sources.iter().map(|s| s.id()).collect();
        assert_eq!(sources, vec!["wt", "alpha", "b_push"]);
        // The push registry was cleared and holds exactly the loaded push adapter.
        assert_eq!(c.push.ids(), vec!["b_push"]);
        assert_eq!(c.push.push("b_push", json!({}), None), Err(PushError::BadToken));
        assert_eq!(c.push.push("b_push", json!({}), Some("t")), Ok(()));
    }

    #[test]
    fn adapters_can_be_switched_off() {
        let dir = TempDir::new("off");
        dir.write("a.json", r#"{ "type": "http_push" }"#);
        let c = ctx(&dir.0);
        let cfg = GamesConfig {
            adapters: false,
            ..no_wt()
        };
        let loaded = load(&cfg, &c);
        assert_eq!(loaded.adapters.len(), 1, "only the built-in integration is listed");
        assert!(loaded.sources.is_empty());
        assert!(c.push.ids().is_empty());
    }

    #[test]
    fn oversized_files_are_rejected() {
        let dir = TempDir::new("big");
        let big = format!(r#"{{ "type": "http_push", "description": "{}" }}"#, "x".repeat(MAX_ADAPTER_FILE as usize));
        dir.write("big.json", &big);
        let loaded = load(&no_wt(), &ctx(&dir.0));
        assert!(loaded.adapters[1].error.as_ref().unwrap().contains("larger than"));
    }

    #[test]
    fn a_bad_war_thunder_url_is_reported() {
        let cfg = GamesConfig {
            war_thunder: WarThunderConfig {
                url: "ftp://x".into(),
                ..Default::default()
            },
            adapters: false,
            ..Default::default()
        };
        let loaded = load(&cfg, &ctx(Path::new("/nope")));
        assert!(loaded.adapters[0].error.as_ref().unwrap().contains("url"));
        assert!(loaded.sources.is_empty());
    }

    /// Settings of a version that read Star Citizen's telemetry still load: that part
    /// is left out, the rest is kept.
    #[test]
    fn older_star_citizen_settings_load_without_it() {
        let old = json!({
            "war_thunder": { "enabled": false },
            "star_citizen": { "enabled": true, "notice_accepted": true, "port": 2943, "passphrase": "Abc123xyz" },
            "adapters": false,
        });
        let c: GamesConfig = serde_json::from_value(old).unwrap();
        assert_eq!(c, GamesConfig { adapters: false, ..no_wt() });
        assert!(!serde_json::to_string(&c).unwrap().contains("Abc123xyz"));
        assert!(load(&c, &ctx(Path::new("/surely/not/there"))).sources.is_empty());
    }

    #[test]
    fn validation_returns_the_id_or_the_problem() {
        assert_eq!(validate_adapter(&json!({ "id": "cs2", "type": "http_push" })), Ok("cs2".into()));
        assert!(validate_adapter(&json!({ "type": "http_push" })).unwrap_err().contains("`id` is missing"));
        for t in adapter_templates() {
            assert_eq!(validate_adapter(&t), Ok(t["id"].as_str().unwrap().to_string()));
        }
    }

    #[test]
    fn plans_tell_what_changed() {
        let dir = TempDir::new("plan");
        dir.write("a.json", r#"{ "type": "http_push" }"#);
        dir.write("b.json", r#"{ "type": "udp_json", "bind": 4999 }"#);
        dir.write("c.json", r#"{ "type": "http_push", "enabled": false }"#);
        let c = ctx(&dir.0);
        let before = plan(&no_wt(), &c).runnable();
        let ids: Vec<&str> = before.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(plan(&no_wt(), &c).runnable(), before, "nothing changed");
        // Only b changes.
        dir.write("b.json", r#"{ "type": "udp_json", "bind": 5000 }"#);
        let after = plan(&no_wt(), &c).runnable();
        assert_eq!(after[0], before[0]);
        assert_ne!(after[1], before[1]);
        // Building only b registers no inbox for a.
        let built = plan(&no_wt(), &c).build(&c, |id, _| id == "b");
        assert_eq!(built.len(), 1);
        assert_eq!(built[0].source.id(), "b");
        assert!(c.push.ids().is_empty());
        let built = plan(&no_wt(), &c).build(&c, |id, _| id == "a");
        assert_eq!((built.len(), c.push.ids()), (1, vec!["a".to_string()]));
        // War Thunder's settings are part of its fingerprint.
        let wt = |player: &str| {
            let cfg = GamesConfig {
                war_thunder: WarThunderConfig { player_name: Some(player.into()), ..Default::default() },
                adapters: false,
                ..Default::default()
            };
            plan(&cfg, &c).runnable()
        };
        assert_eq!(wt("a"), wt("a"));
        assert_ne!(wt("a"), wt("b"));
    }

    #[test]
    fn auto_profile_rules_need_a_process_or_a_time() {
        let rule = |v: serde_json::Value| -> AutoProfileRule { serde_json::from_value(v).unwrap() };
        let applies = |r: &AutoProfileRule, runs: Option<&str>, hour: u8| {
            r.applies(&Moment {
                running: &|p| runs.is_some_and(|x| x == p),
                time: LocalTime::new(0, hour, 0),
                fullscreen_game: false,
                microphone: false,
                plugged_in: &|_| false,
            })
        };
        let game = rule(json!({ "process": "aces.exe", "profile": "Game" }));
        assert!(game.check().is_ok() && game.time.is_none());
        assert!(applies(&game, Some("aces.exe"), 12));
        assert!(!applies(&game, None, 12));
        let evening = rule(json!({ "profile": "Calm", "time": { "from": "18:00", "to": "23:00" } }));
        assert!(evening.check().is_ok());
        assert!(applies(&evening, None, 19) && !applies(&evening, None, 12));
        let both = rule(json!({ "process": "cs2", "profile": "Night", "time": { "from": "22:00", "to": "06:00" } }));
        assert!(applies(&both, Some("cs2"), 23) && !applies(&both, None, 23) && !applies(&both, Some("cs2"), 12));
        let neither = rule(json!({ "process": " ", "profile": "X" }));
        assert!(neither.check().unwrap_err().contains("process name is empty"));
        assert!(!applies(&neither, Some(" "), 12));
        let bad = rule(json!({ "profile": "X", "time": { "from": "7pm", "to": "23:00" } }));
        let e = check_auto_profiles(&[game.clone(), bad]).unwrap_err();
        assert!(e.starts_with("auto-profile rule 2: time.from"), "{e}");
        let mut off = evening.clone();
        off.enabled = false;
        assert!(!applies(&off, None, 19));
        // Rules without a time are saved as before.
        assert!(serde_json::to_value(&game).unwrap().get("time").is_none());
    }

    #[test]
    fn a_rules_program_is_a_game_only_when_the_rule_is_on_switches_and_isnt_marked_otherwise() {
        let rule = |v: serde_json::Value| -> AutoProfileRule { serde_json::from_value(v).unwrap() };
        // A rule from before, without the mark: as today.
        assert!(rule(json!({ "process": "eldenring.exe", "profile": "Game" })).is_game());
        assert!(rule(json!({ "process": "eldenring.exe", "profile": "Game", "game": true })).is_game());
        assert!(!rule(json!({ "process": "photoshop.exe", "profile": "Work", "game": false })).is_game());
        assert!(!rule(json!({ "process": "eldenring.exe", "profile": "Game", "enabled": false })).is_game());
        assert!(!rule(json!({ "process": "icue.exe", "profile": "", "pause_devices": ["ram"] })).is_game(), "only pauses");
        assert!(!rule(json!({ "profile": "Night", "time": { "from": "22:00", "to": "06:00" } })).is_game());
        // Saved only where it was set.
        let plain = rule(json!({ "process": "a.exe", "profile": "B" }));
        assert!(serde_json::to_value(&plain).unwrap().get("game").is_none());
        assert_eq!(serde_json::to_value(rule(json!({ "process": "a.exe", "profile": "B", "game": false }))).unwrap()["game"], json!(false));
    }

    #[test]
    fn config_defaults_and_round_trip() {
        let c: GamesConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(c, GamesConfig::default());
        assert!(c.war_thunder.enabled && c.adapters);
        assert_eq!(c.war_thunder.url, "http://127.0.0.1:8111");
        let c: GamesConfig = serde_json::from_value(json!({
            "war_thunder": { "player_name": "me", "hud_patterns": [ { "pattern": "x", "event": "kill" } ] },
            "auto_profiles": [ { "process": "aces.exe", "profile": "WT" } ]
        }))
        .unwrap();
        assert_eq!(c.war_thunder.player_name.as_deref(), Some("me"));
        assert_eq!(c.war_thunder.hud_patterns[0].event, "kill");
        assert!(c.auto_profiles[0].enabled && c.auto_profiles[0].pause_devices.is_empty());
        let back: GamesConfig = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn game_lighting_settings_read_leniently() {
        use candela_core::LightingSdk::{Asus, Corsair, LightFx, Logitech, Razer, SteelSeries};
        // A file from before the other sources: Razer's settings as they were.
        let c: GamesConfig =
            serde_json::from_value(json!({ "chroma": { "enabled": true, "blocked": ["wallpaper64.exe"] } })).unwrap();
        let l = c.game_lighting();
        assert!(l.enabled(Razer) && !l.enabled(Logitech) && !l.enabled(Corsair) && !l.enabled(LightFx));
        assert!(!l.enabled(SteelSeries) && !l.enabled(Asus));
        assert!(l.is_blocked("Wallpaper64.exe"));
        assert_eq!(l.lighting.order, [Razer, Corsair, Logitech, SteelSeries, Asus, LightFx]);
        // Unknown ids are dropped, repeated ones too; missing ones come last.
        for (order, want) in [
            (json!([]), [Razer, Corsair, Logitech, SteelSeries, Asus, LightFx]),
            (json!(["lightfx", "nope", 7, "razer", "lightfx"]), [LightFx, Razer, Corsair, Logitech, SteelSeries, Asus]),
            (json!(["logitech", "corsair", "lightfx", "razer"]), [Logitech, Corsair, LightFx, Razer, SteelSeries, Asus]),
        ] {
            let c: GamesConfig = serde_json::from_value(json!({ "lighting": { "order": order } })).unwrap();
            assert_eq!(c.lighting.order, want);
            assert_eq!(serde_json::from_value::<GamesConfig>(serde_json::to_value(&c).unwrap()).unwrap(), c);
        }
        let mut other = GamesConfig { adapters: false, ..Default::default() };
        other.set_game_lighting(l.clone());
        assert_eq!(other.game_lighting(), l);
        assert!(!other.adapters, "the rest is left alone");
        assert!(l.any_library_enabled());
        let corsair: GamesConfig = serde_json::from_value(json!({ "corsair": { "enabled": true } })).unwrap();
        assert!(corsair.game_lighting().any_enabled() && !corsair.game_lighting().any_library_enabled());
    }
}
