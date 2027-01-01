//! Profiles: which one runs, and the auto-profile rules that switch to a game's
//! profile while the game runs (or at certain times of day, while a game fills the
//! screen, the microphone is in use or a device is plugged in).
//!
//! - The *selected* profile is the user's choice, stored as `active_profile` in
//!   the configuration.
//! - The *active* profile is the one whose scene the engine runs. It differs from
//!   the selected one while an auto-profile rule applies.
//!
//! A thread checks `games.auto_profiles` about every 2 seconds, and as soon as the
//! list of running programs is new. A rule applies while it is enabled and all its
//! conditions hold: its process runs, the local time is inside its `time` window,
//! and what `triggers.rs` looks at for it (each only if the rule has it). A program
//! counts for 10 seconds after it was last seen (`triggers.rs`), so a game that
//! starts itself anew keeps its profile and its paused devices; a rule changed or
//! removed counts at once. The first rule that applies chooses
//! the profile; when no rule applies any more, the selected profile comes back. A
//! profile chosen by hand while a rule applies wins until that rule stops
//! applying (the game exits). Automatic switches are never written to the
//! configuration.
//!
//! Every rule that applies pauses its `pause_devices` (the union of them, see
//! [`crate::devices::DeviceManager::set_paused`]), whatever profile runs. While
//! that includes a device Candela reaches over the SMBus (graphics card or RAM
//! lighting), the CPU temperature isn't read through PawnIO either
//! ([`candela_sensors::pause_kernel_access`]): pausing those devices is how the
//! user keeps Candela away from the kernel driver while such a game runs. The
//! motherboard's fans are paused with them on Windows ([`with_board_fans`]): they
//! would go through PawnIO too. Once every memory stick is paused, the memory bus
//! lets go of PawnIO as well ([`pauses_memory_bus`]), so no handle to the driver
//! is left open. PawnIO's own setup pauses all of them the same way
//! ([`hold_for_pawnio_setup`]).

use crate::devices::DeviceSource;
use crate::state::{AppState, lock};
use candela_games::{AutoProfileRule, LocalTime, Moment};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// How often the rules are checked.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Why a rule switched the profile, as other computers read it: the condition itself
/// (the microphone in use, a game in full screen, a device) is for this PC.
const RULE_APPLIES: &str = "an automatic rule applies";

/// The drivers of devices on the SMBus, and of the motherboard's fan headers (the
/// Super I/O chip, reached through PawnIO on Windows too); their device ids start
/// with `<driver>:`. NVIDIA's lighting zones aren't on a bus, but candela-smbus
/// finds them with the others, so they count like the devices found now
/// (`DeviceSource::Smbus`). Other makers' memory sticks (`dram_lighting`) are
/// on the SMBus too.
const SMBUS_DRIVERS: [&str; 17] = [
    candela_smbus::ene::DRIVER,
    candela_smbus::asus_aura_gpu::DRIVER,
    candela_smbus::gigabyte_gpu::DRIVER,
    candela_smbus::evga_gpu::DRIVER,
    candela_smbus::galax_gpu::DRIVER,
    candela_smbus::palit_gpu::DRIVER,
    candela_smbus::asrock_gpu::DRIVER,
    candela_smbus::pny_gpu::DRIVER,
    candela_smbus::msi_gpu::DRIVER,
    candela_smbus::colorful_gpu::DRIVER,
    candela_smbus::zotac_gpu::DRIVER,
    candela_smbus::powercolor_gpu::DRIVER,
    candela_smbus::sapphire_gpu::DRIVER,
    candela_smbus::corsair_dram::DRIVER,
    candela_smbus::nvidia_illumination::DRIVER,
    candela_sensors::superio::DRIVER,
    candela_smbus::dram_lighting::DRIVER,
];

/// Which profile runs and why.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileState {
    /// The profile whose scene the engine runs.
    pub active: String,
    /// The auto-profile rule that chose the profile (the first that applies).
    pub auto: Option<AutoProfileRule>,
    /// The user chose a profile while `auto` applied: their choice wins until the
    /// rule stops applying.
    pub manual: bool,
    /// The devices every rule that applies pauses.
    pub paused: BTreeSet<String>,
    /// A rule applies because a game runs ([`AutoProfileRule::is_game`]) or fills the
    /// screen: a game is being played (which holds back automatic updates; a rule that
    /// only has a time, or is for a program marked as no game, say, doesn't).
    pub game: bool,
}

impl ProfileState {
    pub fn new(active: impl Into<String>) -> Self {
        Self {
            active: active.into(),
            ..Default::default()
        }
    }

    /// Device ids the rules that apply pause.
    pub fn paused_devices(&self) -> BTreeSet<String> {
        self.paused.clone()
    }
}

/// The rules that apply at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Matched {
    /// The first one, which chooses the profile.
    pub winner: Option<AutoProfileRule>,
    /// The devices they pause, all of them together.
    pub paused: BTreeSet<String>,
    /// Whether one of them applies because a game runs or fills the screen.
    pub game: bool,
}

/// A process name as rules compare it: lowercase, without `.exe`.
fn process_key(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    match lower.strip_suffix(".exe") {
        Some(stem) => stem.to_string(),
        None => lower,
    }
}

/// Whether two rules are the same rule. Edits to other fields (such as
/// `pause_devices`) keep a manual choice in place.
fn same_rule(a: &AutoProfileRule, b: &AutoProfileRule) -> bool {
    let device = |r: &AutoProfileRule| r.device.as_ref().map(|d| d.usb.clone());
    process_key(&a.process) == process_key(&b.process)
        && a.time == b.time
        && a.profile == b.profile
        && (a.fullscreen_game, a.microphone, device(a)) == (b.fullscreen_game, b.microphone, device(b))
}

/// The rules that apply `now`.
pub fn match_rules(rules: &[AutoProfileRule], now: &Moment) -> Matched {
    let mut m = Matched::default();
    for r in rules.iter().filter(|r| r.applies(now)) {
        m.paused.extend(r.pause_devices.iter().cloned());
        m.game |= r.is_game() || r.fullscreen_game;
        if m.winner.is_none() {
            m.winner = Some(r.clone());
        }
    }
    m
}

/// The auto-profile state machine: the next state, from the previous one, the
/// rules that apply now (see [`match_rules`]), the selected profile and which
/// profiles exist.
///
/// A rule whose profile does not exist (or is empty) still applies, but only
/// pauses its devices; the selected profile keeps running.
pub fn decide(
    prev: &ProfileState,
    matched: Matched,
    selected: &str,
    exists: impl Fn(&str) -> bool,
) -> ProfileState {
    let auto = matched.winner;
    let manual = prev.manual
        && matches!((&auto, &prev.auto), (Some(now), Some(before)) if same_rule(now, before));
    let active = match &auto {
        Some(rule) if !manual && exists(&rule.profile) => rule.profile.clone(),
        _ => selected.to_string(),
    };
    ProfileState {
        active,
        auto,
        manual,
        paused: matched.paused,
        game: matched.game,
    }
}

/// Why a profile wasn't switched to.
#[derive(Debug)]
pub enum NotSwitched {
    /// The switch to this profile changes more than the lighting.
    Hardware(String),
    Failed(String),
}

impl std::fmt::Display for NotSwitched {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotSwitched::Hardware(name) => {
                write!(f, "switching to {name} changes fans, graphics cards, monitors or a mouse's settings")
            }
            NotSwitched::Failed(why) => f.write_str(why),
        }
    }
}

impl AppState {
    /// Runs `name`'s scene and records it as the active profile, crossfading from
    /// what shows (`profile_fade_ms`); a quick look covering the lighting ends
    /// (`Engine::set_scene_faded`). Manual and automatic switches both go
    /// through here. Pass the locked profile state.
    pub fn run_profile(&self, ps: &mut ProfileState, name: &str) -> Result<(), String> {
        let scene = lock(&self.config)
            .profiles
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no profile {name:?}"))?;
        let fade = self.profile_fade();
        // (Done already, unless the profile comes from the file and hasn't run yet.)
        scene.prepare();
        lock(&self.engine).set_scene_faded(scene.clone(), fade)?;
        ps.active = name.to_string();
        crate::agents::lights_again(self, &scene);
        self.displays.changed();
        crate::profile_devices::runs(self, name);
        Ok(())
    }

    /// The user's choice: runs `name` and makes it the selected profile. While an
    /// auto-profile rule applies, this choice wins until the rule stops applying.
    pub fn activate_profile(&self, name: &str) -> Result<(), String> {
        self.choose_profile(name, false).map_err(|e| e.to_string())
    }

    /// The same for whoever may only change the lighting (a paired computer, Home
    /// Assistant without the cooling): refused when the switch changes fans, graphics
    /// cards, monitors or a mouse's settings.
    pub fn activate_lighting(&self, name: &str) -> Result<(), NotSwitched> {
        self.choose_profile(name, true)
    }

    fn choose_profile(&self, name: &str, lighting_only: bool) -> Result<(), NotSwitched> {
        // Before any lock: a large one that hasn't run yet takes a while.
        let scene = lock(&self.config).profiles.get(name).cloned();
        scene.iter().for_each(candela_core::SceneSpec::prepare);
        let changed = {
            let mut ps = lock(&self.profile);
            // Looked at under the profile's lock: nothing else switches in between.
            if lighting_only && crate::profile_settings::switch_changes_hardware(&lock(&self.config), &ps.active, name) {
                return Err(NotSwitched::Hardware(name.to_string()));
            }
            let changed = ps.active != name;
            self.run_profile(&mut ps, name).map_err(NotSwitched::Failed)?;
            ps.manual = ps.auto.is_some();
            lock(&self.config).active_profile = name.to_string();
            changed
        };
        self.save_config();
        if changed {
            self.history.event(
                crate::history::EventKind::Profile,
                "switched",
                format!("Profile {name}, chosen by hand"),
                Some(name),
            );
        }
        Ok(())
    }

    /// The name of the profile running now.
    pub fn active_profile(&self) -> String {
        lock(&self.profile).active.clone()
    }

    /// Whether a rule for a program started the profile that runs (not a choice by
    /// hand): its monitors are set without waiting, before the game looks at them
    /// (`displays.rs`). Such a rule ends 10 s after the program, so it doesn't flap.
    pub fn started_by_a_program(&self) -> bool {
        let ps = lock(&self.profile);
        ps.auto.as_ref().is_some_and(|r| !ps.manual && !r.process.trim().is_empty() && r.profile == ps.active)
    }

    /// Renames profile `from` to `to` (already checked: see [`check_new_name`])
    /// with everything that names it: its scene, its fan and GPU settings, the
    /// selected and the running profile, the automatic rules, the alerts and the
    /// hotkeys that switch to it, and what all of these keep while they run,
    /// so nothing is written to a card again and no alert starts afresh. The
    /// lighting goes on as it is: the scene is the same.
    pub fn rename_profile(&self, from: &str, to: &str) -> Result<(), RenameError> {
        {
            // The profile lock is taken before the configuration's.
            let mut ps = lock(&self.profile);
            let mut cfg = lock(&self.config);
            if cfg.profiles.contains_key(to) {
                return Err(RenameError::Taken(to.to_string()));
            }
            let scene = cfg
                .profiles
                .remove(from)
                .ok_or_else(|| RenameError::Missing(from.to_string()))?;
            cfg.profiles.insert(to.to_string(), scene);
            if let Some(settings) = cfg.profile_settings.remove(from) {
                cfg.profile_settings.insert(to.to_string(), settings);
            }
            if cfg.active_profile == from {
                cfg.active_profile = to.to_string();
            }
            rename_in_rules(&mut cfg.games.auto_profiles, from, to);
            for a in &mut cfg.alerts {
                if a.profile.as_deref() == Some(from) {
                    a.profile = Some(to.to_string());
                }
            }
            crate::hotkeys::rename_profile(&mut cfg.hotkeys, from, to);
            if ps.active == from {
                ps.active = to.to_string();
            }
            if let Some(auto) = ps.auto.as_mut().filter(|r| r.profile == from) {
                auto.profile = to.to_string();
            }
        }
        crate::alerts::profile_renamed(self, from, to);
        crate::gpu::profile::renamed(self, from, to);
        crate::hotkeys::profile_renamed(self, from, to);
        self.save_config();
        tracing::info!("profile {from:?} renamed to {to:?}");
        Ok(())
    }

    /// Copies profile `from` as `to` (already checked: see [`check_new_name`]): its
    /// scene, and with `settings` its fan, GPU, monitor and device settings, as they
    /// are saved, whether those devices are plugged in or not. Nothing that switches
    /// to `from` switches to the copy, and nothing runs anew.
    pub fn duplicate_profile(&self, from: &str, to: &str, settings: bool) -> Result<(), RenameError> {
        {
            let mut cfg = lock(&self.config);
            if cfg.profiles.contains_key(to) {
                return Err(RenameError::Taken(to.to_string()));
            }
            let scene = cfg.profiles.get(from).cloned().ok_or_else(|| RenameError::Missing(from.to_string()))?;
            cfg.profiles.insert(to.to_string(), scene);
            let own = if settings { cfg.profile_settings.get(from).filter(|s| !s.is_empty()).cloned() } else { None };
            if let Some(own) = own {
                cfg.profile_settings.insert(to.to_string(), own);
            }
        }
        self.save_config();
        tracing::info!("profile {from:?} copied as {to:?}");
        Ok(())
    }
}

/// Why a profile couldn't be renamed or copied.
#[derive(Debug, PartialEq)]
pub enum RenameError {
    /// No profile of that name.
    Missing(String),
    /// Another profile has the new name.
    Taken(String),
}

/// A new profile name as saved (trimmed), or why it can't be one: as `PUT
/// /api/profiles/{name}` takes them, 1 to 64 characters.
pub fn check_new_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err("profile names must be 1 to 64 characters".into());
    }
    Ok(name.to_string())
}

/// The rules that switch to `from` switch to `to`.
fn rename_in_rules(rules: &mut [AutoProfileRule], from: &str, to: &str) {
    for r in rules.iter_mut().filter(|r| r.profile == from) {
        r.profile = to.to_string();
    }
}

impl AppState {
    /// The place in `games.auto_profiles` of the rule in effect (`auto` of the
    /// profile view): the first enabled rule equal to it; `None` for none, and for
    /// an alert's rule, which isn't in the list (a rule there has a condition).
    fn auto_index(&self, auto: &AutoProfileRule) -> Option<usize> {
        lock(&self.config)
            .games
            .auto_profiles
            .iter()
            .position(|r| r.enabled && r == auto)
    }

    /// `{"active", "selected", "auto", "auto_index", "paused", "quick"}`, as in
    /// `GET /api/profiles` and the live status message (`auto_index`: the rule's
    /// place in `games.auto_profiles`, see [`AppState::auto_index`]; `quick`: the
    /// quick look covering the profile's lighting, see `web/lighting.rs`). `here`: for
    /// this PC; other computers get the rule as [`without_private`] leaves it.
    pub fn profile_view(&self, here: bool) -> Value {
        let ps = lock(&self.profile).clone();
        let selected = lock(&self.config).active_profile.clone();
        let auto_index = ps.auto.as_ref().and_then(|r| self.auto_index(r));
        let auto = ps.auto.map(|r| {
            let mut auto = json!({
                "process": r.process, "profile": r.profile, "pause_devices": r.pause_devices, "time": r.time,
                "fullscreen_game": r.fullscreen_game, "microphone": r.microphone, "device": r.device,
            });
            if !here {
                without_private(&mut auto, &r);
            }
            // An alert chose it: the alert's name.
            if let Some(name) = crate::alerts::behind(self, &r) {
                auto["alert"] = json!(name);
            }
            auto
        });
        let quick = crate::web::lighting::quick_view(self);
        json!({ "active": ps.active, "selected": selected, "auto": auto, "auto_index": auto_index, "paused": ps.paused, "quick": quick })
    }
}

/// Takes out of `view`, the rule `r` as the API has it, what other computers don't get:
/// that it waits for a game that fills the screen, the microphone or a device. Knowing
/// that, a paired phone would see from the running profile when the microphone is in
/// use. In its place is `"private": true`, so a page can say that there is more.
pub fn without_private(view: &mut Value, r: &AutoProfileRule) {
    if let Some(fields) = view.as_object_mut().filter(|_| r.has_newer_condition()) {
        for k in candela_games::conditions::NEWER {
            fields.remove(k);
        }
        fields.insert("private".into(), json!(true));
    }
}

/// (Re)starts the auto-profile thread. It checks the rules right away, then about
/// every 2 seconds and as soon as the list of running programs is new; a previous
/// thread ends.
pub fn spawn(state: Arc<AppState>) {
    let generation = state.auto_gen.fetch_add(1, Ordering::SeqCst) + 1;
    // A new list of programs wakes the thread (only the first time counts).
    let service = Arc::downgrade(&state);
    state.game_ctx.processes.on_change(Box::new(move || {
        if let Some(s) = service.upgrade() {
            s.shutdown.ring();
        }
    }));
    state.shutdown.ring();
    let result = std::thread::Builder::new()
        .name("auto-profiles".into())
        .spawn(move || run(state, generation));
    if let Err(e) = result {
        tracing::error!("cannot start the auto-profile thread: {e}");
    }
}

fn alive(state: &AppState, generation: u64) -> bool {
    !state.shutdown.load(Ordering::Relaxed) && state.auto_gen.load(Ordering::SeqCst) == generation
}

fn run(state: Arc<AppState>, generation: u64) {
    let mut failed = None;
    let mut looker = crate::triggers::Looker::default();
    let mut guard = crate::supervise::Guard::new("the auto-profile thread");
    let processes = &state.game_ctx.processes;
    // A new list of programs rings the service's bell (see `spawn`).
    while alive(&state, generation) {
        let list = processes.changes();
        let round = guard.run(|| {
            looker.look(&state, Instant::now());
            check(&state, |p| processes.is_running(p), &mut failed);
        });
        let deadline = Instant::now() + round.as_ref().err().copied().unwrap_or(CHECK_INTERVAL);
        let new_list = || round.is_ok() && processes.changes() != list;
        state.shutdown.wait_while(deadline, || state.auto_gen.load(Ordering::SeqCst) == generation && !new_list());
    }
}

/// One check of the rules at the local time now (see [`check_at`]).
pub fn check(state: &AppState, running: impl Fn(&str) -> bool, failed: &mut Option<String>) {
    check_at(state, running, crate::gamelog::local_now(), failed);
}

/// One check of the rules at `now`: switches the active profile when needed and
/// pauses or resumes devices (and PawnIO). `running` may be slow (it asks the
/// process watcher), so it is called before taking any lock; the other conditions
/// are as `triggers.rs` found them last, and so is a program that ran until a moment
/// ago (it counts as running for 10 s more). `failed` remembers a
/// profile that could not be started, so the warning is logged once rather than
/// every check.
pub fn check_at(
    state: &AppState,
    running: impl Fn(&str) -> bool,
    now: LocalTime,
    failed: &mut Option<String>,
) {
    let rules = lock(&state.config).games.auto_profiles.clone();
    let triggers = lock(&state.triggers).clone();
    let runs = |p: &str| running(p) || triggers.program_runs(p);
    let moment = Moment {
        running: &runs,
        time: now,
        fullscreen_game: triggers.fullscreen_game(),
        microphone: triggers.microphone(),
        plugged_in: &|usb| triggers.plugged_in(usb),
    };
    let mut matched = match_rules(&rules, &moment);
    // An alert that switches the profile wins while it lasts (`alerts.rs`).
    if let Some(rule) = crate::alerts::profile_rule(state) {
        matched.winner = Some(rule);
    }
    let mut ps = lock(&state.profile);
    // Read under the profile lock, so a manual choice made meanwhile is seen.
    let (selected, profiles) = {
        let cfg = lock(&state.config);
        let names: BTreeSet<String> = cfg.profiles.keys().cloned().collect();
        (cfg.active_profile.clone(), names)
    };
    let mut next = decide(&ps, matched, &selected, |n| profiles.contains(n));
    log_transition(&ps, &next);
    if next.active != ps.active {
        match state.run_profile(&mut ps, &next.active) {
            Ok(()) => {
                *failed = None;
                let why = next
                    .auto
                    .as_ref()
                    .map_or_else(|| "back to the selected profile".to_string(), reason);
                // (Not why, on other computers: see `without_private`.)
                let private = next.auto.as_ref().is_some_and(AutoProfileRule::has_newer_condition);
                state.history.event_with(
                    crate::history::EventKind::Profile,
                    "switched",
                    format!("Profile {}: {why}", next.active),
                    private.then(|| format!("Profile {}: {RULE_APPLIES}", next.active)),
                    Some(&next.active),
                );
            }
            Err(e) => {
                if failed.as_deref() != Some(next.active.as_str()) {
                    tracing::warn!("auto-profile: cannot switch to {:?}: {e}", next.active);
                    *failed = Some(next.active.clone());
                }
                next.active = ps.active.clone();
            }
        }
    }
    *ps = next;
    let paused = ps.paused_devices();
    drop(ps);
    apply_pauses(state, paused);
}

/// One [`apply_pauses`] at a time: the rules' check and PawnIO's setup.
static PAUSING: Mutex<()> = Mutex::new(());

/// While PawnIO's setup runs (`on`), every device Candela reaches through PawnIO
/// is paused (the motherboard's fans hand their headers back first, as for a
/// game), the memory bus lets go and the sensors don't read through it: nothing
/// holds the driver. Off again, what the rules pause is paused and the rest
/// resumes. Only PawnIO's setup calls it.
pub fn hold_for_pawnio_setup(state: &AppState, on: bool) {
    state.pawnio_setup.store(on, Ordering::SeqCst);
    let paused = lock(&state.profile).paused_devices();
    apply_pauses(state, paused);
}

/// Pauses `paused` (what the rules that apply pause) and PawnIO's users with
/// them where needed; resumes the rest.
fn apply_pauses(state: &AppState, mut paused: BTreeSet<String>) {
    let _one = lock(&PAUSING);
    let setup = state.pawnio_setup.load(Ordering::SeqCst);
    if setup {
        let found = state.devices.snapshot();
        paused = with_pawnio_users(paused, found.iter().map(|d| (d.source, d.info.id.as_str())));
    }
    let kernel = setup || pauses_smbus(state, &paused);
    // Before the sensors stop, so no header keeps a speed that nothing watches.
    let paused = if kernel && cfg!(windows) {
        let found = state.devices.snapshot();
        with_board_fans(paused, found.iter().map(|d| (d.source, d.info.id.as_str())))
    } else {
        paused
    };
    let memory = {
        let found = state.devices.snapshot();
        let ids = found.iter().filter(|d| d.source == DeviceSource::Smbus).map(|d| d.info.id.as_str());
        setup || pauses_memory_bus(&paused, ids)
    };
    // Before a stick resumes, so the bus may open PawnIO again for it; when they are
    // paused, after: what they send as they stop still goes out.
    if !memory && candela_smbus::pause_memory_bus(false) {
        tracing::info!("auto-profile: the memory sticks may use PawnIO again");
    }
    state.devices.set_paused(&paused);
    if memory && !candela_smbus::pause_memory_bus(true) {
        tracing::info!("auto-profile: every memory stick is paused, so the memory bus lets go of PawnIO too");
    }
    state.fans.set_game_cpu(kernel);
    if candela_sensors::pause_kernel_access(kernel) != kernel {
        tracing::info!(
            "auto-profile: {}",
            if kernel {
                "an SMBus device or the motherboard's fans are paused, so the CPU temperature, the \
                 motherboard's sensors and an NVIDIA card's hot spot and memory aren't read through \
                 PawnIO either"
            } else {
                "reading temperatures and the motherboard's sensors through PawnIO again"
            }
        );
    }
}

/// Whether these paused devices include one Candela reaches over the SMBus, or the
/// motherboard's fan headers (on Windows through PawnIO as well).
fn pauses_smbus(state: &AppState, paused: &BTreeSet<String>) -> bool {
    if paused.is_empty() {
        return false;
    }
    let found: BTreeSet<String> = state
        .devices
        .snapshot()
        .into_iter()
        .filter(|d| matches!(d.source, DeviceSource::Smbus | DeviceSource::SuperIo))
        .map(|d| d.info.id)
        .collect();
    reaches_smbus(paused, &found)
}

/// Whether every device on the memory SMBus among `found` (the SMBus devices' ids)
/// is among `paused`, and there is one: then the memory bus lets go of PawnIO
/// ([`candela_smbus::pause_memory_bus`]) as the CPU temperature and the Super I/O
/// chip do. A stick that runs keeps it.
fn pauses_memory_bus<'a>(paused: &BTreeSet<String>, found: impl Iterator<Item = &'a str>) -> bool {
    let on_memory_bus = |id: &str| {
        let mut parts = id.split(':');
        let driver = parts.next().unwrap_or_default();
        [candela_smbus::corsair_dram::DRIVER, candela_smbus::dram_lighting::DRIVER].contains(&driver)
            && parts.next() == Some(candela_smbus::RAM_BUS)
    };
    let mut any = false;
    for id in found.filter(|id| on_memory_bus(id)) {
        if !paused.contains(id) {
            return false;
        }
        any = true;
    }
    any
}

/// `paused` and the motherboard's fan devices of `found`. While PawnIO is paused
/// their speeds and temperatures aren't read, and a fan write would go through it:
/// pausing them gives the headers their exit settings first.
fn with_board_fans<'a>(
    mut paused: BTreeSet<String>,
    found: impl Iterator<Item = (DeviceSource, &'a str)>,
) -> BTreeSet<String> {
    paused.extend(found.filter(|(s, _)| *s == DeviceSource::SuperIo).map(|(_, id)| id.to_string()));
    paused
}

/// `paused` and every device of `found` that may reach the hardware through
/// PawnIO: the SMBus devices and the motherboard's fans.
fn with_pawnio_users<'a>(
    paused: BTreeSet<String>,
    found: impl Iterator<Item = (DeviceSource, &'a str)> + Clone,
) -> BTreeSet<String> {
    let mut paused = with_board_fans(paused, found.clone());
    paused.extend(found.filter(|(s, _)| *s == DeviceSource::Smbus).map(|(_, id)| id.to_string()));
    paused
}

/// Whether any of `paused` is an SMBus device or a motherboard fan device: one of
/// `found` (those found now), or, when it isn't connected now, one with such a
/// driver's id.
fn reaches_smbus(paused: &BTreeSet<String>, found: &BTreeSet<String>) -> bool {
    let named = |id: &str| {
        SMBUS_DRIVERS
            .iter()
            .any(|d| id.strip_prefix(d).is_some_and(|r| r.starts_with(':')))
    };
    paused.iter().any(|id| found.contains(id) || named(id))
}

/// Why a rule applies, for the history: `aces.exe is running`,
/// `HOTAS Warthog is plugged in and the microphone is in use (18:00–23:00)`.
fn reason(rule: &AutoProfileRule) -> String {
    reason_with(rule, str::to_string)
}

/// [`reason`] for the log: the program and the device in quotes, which a problem report
/// leaves out.
fn said(rule: &AutoProfileRule) -> String {
    reason_with(rule, |name| format!("{name:?}"))
}

fn reason_with(rule: &AutoProfileRule, name: impl Fn(&str) -> String) -> String {
    let process = rule.process.trim();
    let mut why = Vec::new();
    if !process.is_empty() {
        why.push(format!("{} is running", name(process)));
    }
    if rule.fullscreen_game {
        why.push("a game fills the screen".into());
    }
    if let Some(d) = &rule.device {
        let called = if d.name.trim().is_empty() { &d.usb } else { &d.name };
        why.push(format!("{} is plugged in", name(called)));
    }
    if rule.microphone {
        why.push("the microphone is in use".into());
    }
    let why = why.join(" and ");
    match rule.time.as_ref().map(|t| format!("{}–{}", t.from, t.to)) {
        Some(t) if why.is_empty() => format!("it's {t}"),
        Some(t) => format!("{why} ({t})"),
        // Only an alert's rule has no condition (see `alerts::profile_rule`).
        None if why.is_empty() => "an alert is on".into(),
        None => why,
    }
}

fn log_transition(prev: &ProfileState, next: &ProfileState) {
    match (&prev.auto, &next.auto) {
        (Some(before), Some(now)) if same_rule(before, now) => {}
        (_, Some(now)) => {
            tracing::info!("auto-profile: {}; profile {:?}", said(now), now.profile)
        }
        (Some(before), None) => tracing::info!(
            "auto-profile: {} no more; back to the selected profile",
            said(before)
        ),
        (None, None) => {}
    }
    if prev.paused != next.paused {
        let list: Vec<&str> = next.paused.iter().map(String::as_str).collect();
        tracing::info!(
            "auto-profile: {}",
            if list.is_empty() {
                "no device paused".to_string()
            } else {
                format!("pausing {}", list.join(", "))
            }
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_games::TimeWindow;

    fn rule(process: &str, profile: &str) -> AutoProfileRule {
        AutoProfileRule {
            process: process.into(),
            profile: profile.into(),
            ..Default::default()
        }
    }

    fn timed(profile: &str, from: &str, to: &str) -> AutoProfileRule {
        AutoProfileRule {
            time: Some(TimeWindow {
                from: from.into(),
                to: to.into(),
                days: Vec::new(),
            }),
            ..rule("", profile)
        }
    }

    /// Monday at noon.
    const NOON: LocalTime = LocalTime {
        weekday: 0,
        minute: 12 * 60,
    };

    /// Runs `decide` with these processes running at `now` and the profiles
    /// "Default", "Game", "Racing" and "Night" existing.
    fn step_at(
        prev: &ProfileState,
        rules: &[AutoProfileRule],
        running: &[&str],
        selected: &str,
        now: LocalTime,
    ) -> ProfileState {
        let running: Vec<String> = running.iter().map(|p| process_key(p)).collect();
        let runs = |p: &str| running.contains(&process_key(p));
        step_in(prev, rules, &Moment { running: &runs, time: now, ..QUIET }, selected)
    }

    /// Nothing runs and nothing is so, at noon.
    const QUIET: Moment = Moment {
        running: &|_| false,
        time: NOON,
        fullscreen_game: false,
        microphone: false,
        plugged_in: &|_| false,
    };

    fn step_in(prev: &ProfileState, rules: &[AutoProfileRule], now: &Moment, selected: &str) -> ProfileState {
        decide(prev, match_rules(rules, now), selected, |n| {
            ["Default", "Game", "Racing", "Night"].contains(&n)
        })
    }

    fn step(
        prev: &ProfileState,
        rules: &[AutoProfileRule],
        running: &[&str],
        selected: &str,
    ) -> ProfileState {
        step_at(prev, rules, running, selected, NOON)
    }

    #[test]
    fn a_rule_counts_as_a_game_only_when_its_program_is_one() {
        let game = |rules: &[AutoProfileRule], running: &[&str]| step(&ProfileState::new("Default"), rules, running, "Default").game;
        assert!(game(&[rule("eldenring.exe", "Game")], &["eldenring"]));
        let mut work = rule("blender.exe", "Game");
        work.game = Some(false);
        assert!(!game(&[work], &["blender"]), "marked as no game");
        let mut pauses = rule("icue.exe", "");
        pauses.pause_devices = vec!["ram".into()];
        assert!(!game(&[pauses], &["icue"]), "only pauses");
        let full = AutoProfileRule { fullscreen_game: true, ..rule("", "Game") };
        assert!(step_in(&ProfileState::new("Default"), &[full], &Moment { fullscreen_game: true, ..QUIET }, "Default").game);
    }

    #[test]
    fn switches_to_the_game_profile_and_back() {
        let rules = [rule("aces.exe", "Game")];
        let idle = step(&ProfileState::new("Default"), &rules, &[], "Default");
        assert_eq!(idle, ProfileState::new("Default"));
        let playing = step(&idle, &rules, &["aces"], "Default");
        assert_eq!(playing.active, "Game");
        assert_eq!(playing.auto.as_ref().unwrap().process, "aces.exe");
        assert!(!playing.manual && playing.game);
        let done = step(&playing, &rules, &[], "Default");
        assert_eq!(done, ProfileState::new("Default"));
    }

    #[test]
    fn a_manual_choice_wins_until_the_game_exits() {
        let rules = [rule("aces.exe", "Game")];
        let playing = step(&ProfileState::new("Default"), &rules, &["aces"], "Default");
        // What `activate_profile` does: the choice becomes the selected profile.
        let chosen = ProfileState {
            active: "Racing".into(),
            manual: true,
            ..playing
        };
        let still = step(&chosen, &rules, &["aces"], "Racing");
        assert_eq!(still.active, "Racing");
        assert!(still.manual && still.auto.is_some());
        let exited = step(&still, &rules, &[], "Racing");
        assert_eq!(exited, ProfileState::new("Racing"));
        // The next time the game starts, the rule applies again.
        let again = step(&exited, &rules, &["aces"], "Racing");
        assert_eq!(again.active, "Game");
        assert!(!again.manual);
    }

    #[test]
    fn first_enabled_running_rule_wins() {
        let mut off = rule("cs2", "Racing");
        off.enabled = false;
        let rules = [off, rule("aces.exe", "Game"), rule("cs2", "Racing")];
        let s = step(
            &ProfileState::new("Default"),
            &rules,
            &["cs2", "aces"],
            "Default",
        );
        assert_eq!(s.active, "Game");
        let s = step(&s, &rules, &["CS2.EXE"], "Default");
        assert_eq!(s.active, "Racing");
    }

    #[test]
    fn another_rule_taking_over_ends_a_manual_choice() {
        let rules = [rule("aces", "Game"), rule("cs2", "Racing")];
        let s = step(&ProfileState::new("Default"), &rules, &["cs2"], "Default");
        let chosen = ProfileState {
            active: "Default".into(),
            manual: true,
            ..s
        };
        let s = step(&chosen, &rules, &["cs2", "aces"], "Default");
        assert_eq!(s.active, "Game");
        assert!(!s.manual);
    }

    #[test]
    fn rule_without_a_profile_only_pauses() {
        let mut r = rule("valorant", "");
        r.pause_devices = vec!["openrgb:ram".into()];
        let s = step(
            &ProfileState::new("Default"),
            &[r],
            &["VALORANT.exe"],
            "Default",
        );
        assert_eq!(s.active, "Default");
        assert_eq!(
            s.paused_devices(),
            BTreeSet::from(["openrgb:ram".to_string()])
        );
    }

    #[test]
    fn editing_pause_devices_keeps_the_manual_choice() {
        let rules = [rule("aces", "Game")];
        let s = step(&ProfileState::new("Default"), &rules, &["aces"], "Default");
        let chosen = ProfileState {
            active: "Default".into(),
            manual: true,
            ..s
        };
        let mut edited = rule("aces.exe", "Game");
        edited.pause_devices = vec!["x".into()];
        let s = step(&chosen, &[edited], &["aces"], "Default");
        assert_eq!(s.active, "Default");
        assert!(s.manual);
        assert_eq!(s.paused_devices().len(), 1);
    }

    #[test]
    fn every_rule_that_applies_pauses_its_devices() {
        let mut game = rule("aces", "Game");
        game.pause_devices = vec!["corsair_dram:piix4:18".into()];
        let mut anti_cheat = rule("valorant", "");
        anti_cheat.pause_devices = vec!["asus_ene_gpu:0".into(), "corsair_dram:piix4:18".into()];
        let mut off = rule("aces", "");
        off.enabled = false;
        off.pause_devices = vec!["never".into()];
        let rules = [game, anti_cheat, off];
        let both = step(
            &ProfileState::new("Default"),
            &rules,
            &["aces", "valorant"],
            "Default",
        );
        assert_eq!(both.active, "Game", "the profile comes from the first rule");
        assert_eq!(
            both.paused_devices(),
            BTreeSet::from([
                "asus_ene_gpu:0".to_string(),
                "corsair_dram:piix4:18".to_string()
            ])
        );
        let one = step(&both, &rules, &["valorant"], "Default");
        assert_eq!(one.active, "Default");
        assert_eq!(one.auto.as_ref().unwrap().process, "valorant");
        assert_eq!(one.paused_devices().len(), 2);
        let none = step(&one, &rules, &[], "Default");
        assert!(none.paused_devices().is_empty() && none.auto.is_none());
    }

    #[test]
    fn pausing_pawnio_pauses_the_motherboards_fans_too() {
        let paused = BTreeSet::from(["corsair_dram:piix4_0:19".to_string()]);
        let found = [
            (DeviceSource::Smbus, "corsair_dram:piix4_0:19"),
            (DeviceSource::SuperIo, "superio:0290"),
            (DeviceSource::Hid, "hid:hub"),
        ];
        let all = with_board_fans(paused, found.into_iter());
        assert_eq!(all.into_iter().collect::<Vec<_>>(), ["corsair_dram:piix4_0:19", "superio:0290"]);
    }

    #[test]
    fn pausing_an_smbus_device_keeps_pawnio_off_too() {
        let set = |ids: &[&str]| {
            ids.iter()
                .map(|s| s.to_string())
                .collect::<BTreeSet<String>>()
        };
        let found = set(&["corsair_dram:piix4_0:19"]);
        assert!(reaches_smbus(&set(&["corsair_dram:piix4_0:19"]), &found));
        assert!(
            reaches_smbus(&set(&["virtual:ram1", "asus_ene_gpu:pci1"]), &found),
            "not connected, but its driver says SMBus"
        );
        assert!(reaches_smbus(&set(&["nvidia_illumination:pci-01:00.0"]), &found));
        assert!(reaches_smbus(&set(&["gigabyte_gpu:pci-01:00.0"]), &found));
        assert!(!reaches_smbus(
            &set(&["openrgb:ram", "hid:keyboard"]),
            &found
        ));
        assert!(!reaches_smbus(&set(&["corsair_dramx:1"]), &found));
        // The motherboard's fan headers go through PawnIO on Windows too.
        assert!(reaches_smbus(&set(&["superio:0290"]), &found));
        assert!(
            reaches_smbus(&set(&["dram_lighting:piix4-0:71"]), &found),
            "another maker's stick"
        );
        assert!(!reaches_smbus(&set(&[]), &found));
    }

    #[test]
    fn pawnios_setup_pauses_every_device_that_reaches_pawnio() {
        let found = [
            (DeviceSource::Smbus, "dram_lighting:piix4-0:58"),
            (DeviceSource::Smbus, "asus_ene_gpu:pci-01:00.0"),
            (DeviceSource::SuperIo, "superio:0290"),
            (DeviceSource::Hid, "hid:keyboard"),
        ];
        let paused = with_pawnio_users(BTreeSet::from(["hid:mouse".to_string()]), found.iter().copied());
        let ids: Vec<&str> = paused.iter().map(String::as_str).collect();
        assert_eq!(
            ids,
            ["asus_ene_gpu:pci-01:00.0", "dram_lighting:piix4-0:58", "hid:mouse", "superio:0290"]
        );
        let ram = paused.iter().map(String::as_str);
        assert!(pauses_memory_bus(&paused, ram), "the memory bus lets go too");
    }

    #[test]
    fn the_memory_bus_lets_go_of_pawnio_once_every_stick_is_paused() {
        let set = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<BTreeSet<String>>();
        let sticks = ["dram_lighting:piix4-0:58", "dram_lighting:piix4-0:59", "asus_ene_gpu:pci-01:00.0"];
        let found = || sticks.iter().copied();
        let both = set(&["dram_lighting:piix4-0:58", "dram_lighting:piix4-0:59"]);
        assert!(pauses_memory_bus(&both, found()), "the graphics card isn't on that bus");
        // One stick still runs: it needs the bus.
        assert!(!pauses_memory_bus(&set(&["dram_lighting:piix4-0:58"]), found()));
        assert!(!pauses_memory_bus(&set(&["asus_ene_gpu:pci-01:00.0"]), found()));
        // Corsair's kit is one device for all its sticks.
        let corsair = || ["corsair_dram:piix4-0", "superio:0290"].into_iter();
        assert!(pauses_memory_bus(&set(&["corsair_dram:piix4-0"]), corsair()));
        assert!(!pauses_memory_bus(&set(&["superio:0290"]), corsair()));
        // Without sticks there is no memory bus to let go of.
        assert!(!pauses_memory_bus(&set(&["asus_ene_gpu:pci-01:00.0"]), ["asus_ene_gpu:pci-01:00.0"].into_iter()));
        assert!(!pauses_memory_bus(&set(&[]), std::iter::empty()));
        // A device on another bus isn't on this one.
        assert!(!pauses_memory_bus(&set(&["dram_lighting:i2c-3:58"]), ["dram_lighting:i2c-3:58"].into_iter()));
    }

    #[test]
    fn the_first_rule_that_applies_wins_whatever_it_waits_for() {
        let stick = AutoProfileRule {
            device: Some(candela_games::PluggedDevice { usb: "044f:0402".into(), name: "HOTAS Warthog".into() }),
            ..rule("", "Racing")
        };
        let call = AutoProfileRule { microphone: true, ..rule("", "Night") };
        let game = AutoProfileRule { fullscreen_game: true, ..rule("", "Game") };
        let rules = [stick, call, game];
        let plugged_in = |usb: &str| usb == "044f:0402";
        let all = Moment { fullscreen_game: true, microphone: true, plugged_in: &plugged_in, ..QUIET };
        let s = step_in(&ProfileState::new("Default"), &rules, &all, "Default");
        assert_eq!(s.active, "Racing");
        assert!(s.game, "a game fills the screen, whichever rule chose the profile");
        let s = step_in(&s, &rules, &Moment { fullscreen_game: true, microphone: true, ..QUIET }, "Default");
        assert_eq!((s.active.as_str(), s.auto.as_ref().map(reason).as_deref()), ("Night", Some("the microphone is in use")));
        let s = step_in(&s, &rules, &Moment { fullscreen_game: true, ..QUIET }, "Default");
        assert_eq!(s.active, "Game");
        // A choice by hand wins until this rule stops applying.
        let chosen = ProfileState { active: "Default".into(), manual: true, ..s };
        let s = step_in(&chosen, &rules, &Moment { fullscreen_game: true, ..QUIET }, "Default");
        assert!(s.manual && s.active == "Default");
        let s = step_in(&s, &rules, &Moment { microphone: true, ..QUIET }, "Default");
        assert!(!s.manual && !s.game && s.active == "Night", "another rule took over; a call is no game");
        assert_eq!(step_in(&s, &rules, &QUIET, "Default"), ProfileState::new("Default"));
    }

    #[test]
    fn why_a_rule_applies_names_all_its_conditions() {
        assert_eq!(reason(&rule("aces.exe", "Game")), "aces.exe is running");
        assert_eq!(reason(&timed("Night", "22:00", "07:00")), "it's 22:00–07:00");
        let device = |name: &str| Some(candela_games::PluggedDevice { usb: "044f:0402".into(), name: name.into() });
        let all = AutoProfileRule {
            process: "dcs.exe".into(),
            fullscreen_game: true,
            microphone: true,
            device: device("HOTAS Warthog"),
            ..timed("Game", "18:00", "23:00")
        };
        assert_eq!(
            reason(&all),
            "dcs.exe is running and a game fills the screen and HOTAS Warthog is plugged in and the microphone is in use (18:00–23:00)"
        );
        assert_eq!(reason(&AutoProfileRule { device: device(""), ..Default::default() }), "044f:0402 is plugged in");
        assert_eq!(reason(&AutoProfileRule::default()), "an alert is on");
    }

    #[test]
    fn time_rules_follow_the_clock() {
        let at = |weekday: u8, h: u8, m: u8| LocalTime::new(weekday, h, m);
        let mut night = timed("Night", "22:00", "07:00");
        night.pause_devices = vec!["corsair_dram:piix4:18".into()];
        let rules = [rule("aces", "Game"), night];
        let s = step_at(
            &ProfileState::new("Default"),
            &rules,
            &[],
            "Default",
            at(0, 21, 59),
        );
        assert_eq!(s.active, "Default");
        let s = step_at(&s, &rules, &[], "Default", at(0, 22, 0));
        assert_eq!(s.active, "Night");
        assert!(!s.game, "a time rule is no game: updates may install");
        assert_eq!(s.paused_devices().len(), 1);
        // Over midnight, and a game started meanwhile wins the profile; the night
        // rule still pauses its devices.
        let s = step_at(&s, &rules, &["aces"], "Default", at(1, 3, 0));
        assert_eq!(s.active, "Game");
        assert!(s.game);
        assert_eq!(s.paused_devices().len(), 1);
        let s = step_at(&s, &rules, &[], "Default", at(1, 7, 0));
        assert_eq!(s, ProfileState::new("Default"));
        // A rule with both needs both.
        let both = [AutoProfileRule {
            process: "cs2".into(),
            ..timed("Racing", "18:00", "23:00")
        }];
        assert_eq!(
            step_at(
                &ProfileState::new("Default"),
                &both,
                &["cs2"],
                "Default",
                at(2, 12, 0)
            )
            .active,
            "Default"
        );
        assert_eq!(
            step_at(
                &ProfileState::new("Default"),
                &both,
                &[],
                "Default",
                at(2, 19, 0)
            )
            .active,
            "Default"
        );
        assert_eq!(
            step_at(
                &ProfileState::new("Default"),
                &both,
                &["cs2"],
                "Default",
                at(2, 19, 0)
            )
            .active,
            "Racing"
        );
        // Days count from the window's start.
        let friday = [AutoProfileRule {
            time: Some(TimeWindow {
                from: "22:00".into(),
                to: "02:00".into(),
                days: vec!["fri".into()],
            }),
            ..rule("", "Night")
        }];
        assert_eq!(
            step_at(
                &ProfileState::new("Default"),
                &friday,
                &[],
                "Default",
                at(5, 1, 0)
            )
            .active,
            "Night"
        );
        assert_eq!(
            step_at(
                &ProfileState::new("Default"),
                &friday,
                &[],
                "Default",
                at(4, 1, 0)
            )
            .active,
            "Default"
        );
    }
}
