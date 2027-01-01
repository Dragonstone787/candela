//! Reading a setup file against this PC (what each part holds, what it would
//! replace, what it names that this PC doesn't have, whether it passes the checks)
//! and applying the parts the user ticked. See `docs/design/setup-export.md`,
//! "Import".
//!
//! The file's configuration is read like `config.json` at start (`config/lenient.rs`:
//! the same migrations bring an older file up to date), then each part is checked
//! with the checks its own routes use. A part that fails is refused with its
//! reason; the others can still be applied. Applying writes the files of the parts,
//! puts the parts' fields over the configuration in one change, then makes the
//! running service follow as each part's own routes do ([`follow`]).

use super::file::{self, Opened, PUSH_TOKENS};
use super::foreign::{self, Address, Held};
use super::parts::{self, FOLDERS, Part, Things};
use super::unkept;
use crate::config::{CURRENT_VERSION, Config};
use crate::state::{AppState, lock};
use candela_games::files;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The file's configuration, read and brought up to date.
pub struct Imported {
    pub opened: Opened,
    pub config: Config,
    /// The same as JSON.
    pub value: Value,
    /// The format its configuration was written in, when older than this version's.
    pub migrated_from: Option<u64>,
    /// Parts of its configuration this version couldn't read now, by part: the
    /// parts are refused.
    pub unreadable: BTreeMap<Part, String>,
    /// It is one of this PC's backups, restored: its pairing code comes back too.
    /// A file from elsewhere never replaces the pairing code (it would let
    /// whoever made the file control this PC).
    pub own_backup: bool,
    /// The user ticked that a file from elsewhere may turn untested drivers on
    /// ([`super::foreign`]).
    pub untested: bool,
}

/// Reads the file's configuration as the service reads `config.json`.
pub fn read(opened: Opened) -> Result<Imported, String> {
    let raw: Value = serde_json::from_slice(opened.config()).map_err(|e| format!("config.json: {e}"))?;
    let version = match raw.get("version") {
        None => 0,
        Some(v) => v.as_u64().ok_or("config.json: its version isn't a number")?,
    };
    if version > u64::from(CURRENT_VERSION) {
        return Err(format!(
            "a newer version of Candela made this file (configuration format {version}): update Candela to import it"
        ));
    }
    let before: Vec<Value> = raw
        .get("unreadable")
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(|u| u.get("value").cloned()).collect())
        .unwrap_or_default();
    let config = crate::config::parse_lenient(opened.config())?;
    // What this version set aside now (not what the file kept from before) is
    // damage: the part it is in is refused.
    let mut unreadable = BTreeMap::new();
    for u in &config.unreadable {
        if before.contains(&u.value) {
            continue;
        }
        if let Some(part) = parts::part_of_unreadable(&u.path) {
            unreadable.entry(part).or_insert_with(|| format!("{}: {}", u.path, u.error));
        }
    }
    let value = serde_json::to_value(&config).map_err(|e| e.to_string())?;
    Ok(Imported {
        opened,
        config,
        value,
        migrated_from: (version < u64::from(CURRENT_VERSION)).then_some(version),
        unreadable,
        own_backup: false,
        untested: false,
    })
}

/// A device, screen or graphics card the file names that this PC doesn't have.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Absent {
    /// `device`, `fan_channel`, `screen` or `gpu`.
    pub kind: &'static str,
    pub id: String,
    /// Its name in the file, when it has one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
}

/// What this PC has, for [`Absent`].
#[derive(Default)]
pub struct Here {
    devices: BTreeSet<String>,
    channels: BTreeSet<(String, String)>,
    screens: BTreeSet<String>,
    gpus: BTreeSet<String>,
}

impl Here {
    /// What `state` runs and knows: the devices and screens open now, and those its
    /// configuration has settings for (an unplugged device is still this PC's).
    pub fn of(state: &AppState) -> Self {
        let mut here = Here::default();
        for d in state.devices.snapshot() {
            for c in &d.fan_channels {
                here.channels.insert((d.info.id.clone(), c.id.clone()));
            }
            here.devices.insert(d.info.id.clone());
        }
        for l in state.lcds.snapshot() {
            here.screens.insert(l.info.id.clone());
        }
        let cfg = lock(&state.config);
        here.add_config(&cfg);
        here
    }

    fn add_config(&mut self, cfg: &Config) {
        self.devices.extend(cfg.devices.keys().cloned());
        for (dev, chans) in &cfg.fans {
            self.devices.insert(dev.clone());
            for c in chans.keys() {
                self.channels.insert((dev.clone(), c.clone()));
            }
        }
        self.screens.extend(cfg.lcds.keys().cloned());
        self.gpus.extend(cfg.gpu.saved.keys().cloned());
        self.gpus.extend(cfg.gpu.presets.keys().cloned());
        self.gpus.extend(cfg.gpu_board_sensors.keys().cloned());
    }

    #[cfg(test)]
    pub fn from_config(cfg: &Config) -> Self {
        let mut here = Here::default();
        here.add_config(cfg);
        here
    }
}

/// What `part` of `cfg` (the file's) names that `here` doesn't have.
pub fn absent(part: Part, cfg: &Config, here: &Here) -> Vec<Absent> {
    let name_of = |id: &str| cfg.devices.get(id).and_then(|d| d.name.clone()).unwrap_or_default();
    let mut out = BTreeSet::new();
    let device = |id: &str, out: &mut BTreeSet<Absent>| {
        if !here.devices.contains(id) {
            out.insert(Absent { kind: "device", id: id.to_string(), name: name_of(id) });
        }
    };
    match part {
        Part::Profiles => {
            for scene in cfg.profiles.values() {
                for id in scene.devices.keys() {
                    device(id, &mut out);
                }
            }
            for s in cfg.profile_settings.values() {
                for (dev, chans) in &s.fans {
                    if !here.devices.contains(dev) {
                        device(dev, &mut out);
                        continue;
                    }
                    for c in chans.keys() {
                        if !here.channels.contains(&(dev.clone(), c.clone())) {
                            out.insert(Absent { kind: "fan_channel", id: format!("{dev}/{c}"), name: name_of(dev) });
                        }
                    }
                }
                for gpu in s.gpu.keys() {
                    if !here.gpus.contains(gpu) {
                        out.insert(Absent { kind: "gpu", id: gpu.clone(), name: String::new() });
                    }
                }
                for id in s.devices.keys() {
                    device(id, &mut out);
                }
            }
            for r in &cfg.games.auto_profiles {
                for id in &r.pause_devices {
                    device(id, &mut out);
                }
            }
        }
        Part::Devices => {
            for id in cfg.devices.keys() {
                device(id, &mut out);
            }
        }
        Part::Fans => {
            for (dev, chans) in &cfg.fans {
                if !here.devices.contains(dev) {
                    device(dev, &mut out);
                    continue;
                }
                for c in chans.keys() {
                    if !here.channels.contains(&(dev.clone(), c.clone())) {
                        out.insert(Absent { kind: "fan_channel", id: format!("{dev}/{c}"), name: name_of(dev) });
                    }
                }
            }
        }
        Part::Screens => {
            for id in cfg.lcds.keys() {
                if !here.screens.contains(id) {
                    out.insert(Absent { kind: "screen", id: id.clone(), name: String::new() });
                }
            }
        }
        Part::Gpu => {
            for id in cfg.gpu.saved.keys().chain(cfg.gpu.presets.keys()) {
                if !here.gpus.contains(id) {
                    out.insert(Absent { kind: "gpu", id: id.clone(), name: String::new() });
                }
            }
        }
        _ => {}
    }
    out.into_iter().collect()
}

/// One part as the read answer lists it.
#[derive(Clone, Debug, Serialize)]
pub struct PartView {
    pub id: &'static str,
    /// What the file holds of it, and what this PC has now (what applying replaces).
    pub holds: Things,
    pub here: Things,
    /// The file's part is what this PC has already.
    pub same: bool,
    /// Its share of the file, in bytes.
    pub bytes: u64,
    /// What it names that this PC doesn't have: kept, for when that is here.
    pub absent: Vec<Absent>,
    /// Network lights that must be paired again here (the file has no key for them).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pair_again: Vec<String>,
    /// What the file left out of it (a picture over the size limit).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<file::LeftOut>,
    /// Files of it that won't be applied, and why (a script adapter).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
    /// What applying it alone changes besides (an alert whose profile isn't there
    /// switches to none).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// What of it stays as it is here, the file being from elsewhere ([`foreign`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<Held>,
    /// The file has untested drivers on, this PC off: they come on only when ticked apart.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asks_untested: bool,
    /// Every address it reaches beyond this PC, or might.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<Address>,
    /// Why it is refused; `None` when it can be applied.
    pub refused: Option<String>,
    /// Applying it leaves something for Candela's next start.
    pub later: bool,
    /// It brings fan settings or values of graphics cards that count in full once they are
    /// kept here ([`unkept`]).
    pub unkept: bool,
}

/// The file's folder files of `part` that can be written, by name, and those that
/// can't, with why.
fn usable_files(imported: &Imported, part: Part) -> (Vec<String>, Vec<String>) {
    let mut ok = Vec::new();
    let mut skipped = Vec::new();
    for name in imported.opened.files_of(part) {
        match check_file(Some(&imported.opened), &name, &imported.opened.files[&name]) {
            Ok(()) => ok.push(name),
            Err(why) => skipped.push(format!("{name}: {why}")),
        }
    }
    (ok, skipped)
}

/// Whether folder file `name` (`adapters/x.json`) with `bytes` can be written: checked
/// like its own import. A picture is checked against its details in `opened`; without
/// one (this PC's own) only its name is.
fn check_file(opened: Option<&Opened>, name: &str, bytes: &[u8]) -> Result<(), String> {
    let (folder, stem) = name.split_once('/').unwrap_or(("", name));
    match folder {
        "themes" => check_theme(stem, bytes),
        "adapters" if stem == PUSH_TOKENS => serde_json::from_slice::<BTreeMap<String, String>>(bytes)
            .map(drop)
            .map_err(|e| format!("it can't be read: {e}")),
        "adapters" => crate::shared_files::check_file(crate::shared_files::Kind::Adapter, bytes).map(drop),
        "components" => crate::shared_files::check_file(crate::shared_files::Kind::Component, bytes).map(drop),
        "devices" => crate::shared_files::check_file(crate::shared_files::Kind::Device, bytes).map(drop),
        "pictures" => opened.map_or(Ok(()), |o| check_picture(o, stem)),
        "sounds" => crate::sounds::check_file(stem.trim_end_matches(".wav"), bytes),
        _ => Err("not a file Candela keeps".into()),
    }
}

fn check_theme(stem: &str, bytes: &[u8]) -> Result<(), String> {
    let id = stem.strip_suffix(".json").unwrap_or(stem);
    if !crate::themes::valid_id(id) || crate::themes::reserved(id) {
        return Err("the name is not a theme id Candela can use".into());
    }
    let theme: crate::themes::Theme = serde_json::from_slice(bytes).map_err(|e| format!("not a theme: {e}"))?;
    theme.checked().map(drop)
}

/// A picture's details must be readable and match its file; the picture itself is
/// decoded and encoded again when it is written.
fn check_picture(opened: &Opened, stem: &str) -> Result<(), String> {
    let (id, ext) = stem.rsplit_once('.').unwrap_or((stem, ""));
    if !crate::lcd::pictures::valid_id(id) {
        return Err("not a picture id".into());
    }
    let info_name = format!("pictures/{id}.json");
    let info: crate::lcd::pictures::PictureInfo = opened
        .files
        .get(&info_name)
        .ok_or("its details are missing")
        .and_then(|b| serde_json::from_slice(b).map_err(|_| "its details can't be read"))?;
    if info.id != id {
        return Err("its details are another picture's".into());
    }
    if ext == "json" {
        let file = format!("pictures/{id}.{}", info.format.extension());
        return if opened.files.contains_key(&file) { Ok(()) } else { Err("the picture itself is missing".into()) };
    }
    if ext != info.format.extension() {
        return Err("its details name another format".into());
    }
    Ok(())
}

/// Checks `part` of `c` (the configuration it would make) with the checks its own
/// routes use.
fn check(part: Part, c: &Config) -> Result<(), String> {
    match part {
        Part::Profiles => {
            for (name, scene) in &c.profiles {
                let at = |e: String| format!("profile {name:?}: {e}");
                if name.trim().is_empty() || name.chars().count() > 64 {
                    return Err(format!("profile {name:?}: names must be 1 to 64 characters"));
                }
                scene.check_limits().map_err(|e| at(e.to_string()))?;
                candela_core::Engine::new().set_scene(scene.clone()).map_err(|e| at(e.to_string()))?;
            }
            candela_games::check_auto_profiles(&c.games.auto_profiles).map_err(|e| format!("automatic switches: {e}"))?;
            for (name, s) in &c.profile_settings {
                for (dev, chans) in &s.fans {
                    for (ch, fields) in chans {
                        check_profile_fan(fields).map_err(|e| format!("profile {name:?}, fan {dev}/{ch}: {e}"))?;
                    }
                }
                crate::displays::check(s.displays.clone()).map_err(|e| format!("profile {name:?}, monitors: {e}"))?;
                crate::profile_devices::check_form(s.devices.clone()).map_err(|e| format!("profile {name:?}, {e}"))?;
            }
        }
        Part::Lighting => {
            for (i, rule) in c.thresholds.iter().enumerate() {
                rule.check().map_err(|e| format!("threshold {}: {e}", i + 1))?;
            }
            if let Some(e) = crate::web::lighting::library_problem(&c.lighting_library) {
                return Err(format!("looks and palettes: {e}"));
            }
            if let Some(e) = crate::web::animations::library_problem(&c.animation_library, &Default::default()) {
                return Err(format!("animations: {e}"));
            }
        }
        Part::Devices => {}
        Part::Fans => {
            c.fan_safety.clone().checked().map_err(|e| format!("fan safety: {e}"))?;
            if c.fan_curves.len() > crate::fans::MAX_CURVES {
                return Err(format!("at most {} fan curves", crate::fans::MAX_CURVES));
            }
            let mut ids = BTreeSet::new();
            for curve in &c.fan_curves {
                curve.clone().normalize().map_err(|e| format!("curve {:?}: {e}", curve.name))?;
                if !ids.insert(&curve.id) {
                    return Err(format!("two fan curves have the id {:?}", curve.id));
                }
            }
        }
        Part::Sensors => {
            crate::alerts::check_all(&c.alerts, |p| c.profiles.contains_key(p)).map_err(|e| format!("alerts: {e}"))?;
            crate::calculated::check_all(&c.calculated_sensors).map_err(|e| format!("calculated sensors: {e}"))?;
            crate::sensor_parts::check(&c.sensor_parts).map_err(|e| format!("sensors' parts: {e}"))?;
            crate::sensor_parts::check_cards(&c.graphics_cards).map_err(|e| format!("graphics cards: {e}"))?;
            crate::dashboards::check(&c.dashboards).map_err(|e| format!("dashboards: {e}"))?;
            c.history.clone().checked().map_err(|e| format!("history: {e}"))?;
        }
        Part::Screens => {
            for w in &c.window_screens {
                crate::lcd::window::check_size(w.width, w.height).map_err(|e| format!("dashboard window {:?}: {e}", w.name))?;
            }
            if c.screen.max_fps == 0 || c.screen.max_fps > crate::config::ScreenConfig::MAX_FPS {
                return Err(format!("screen capture: at most {} frames a second", crate::config::ScreenConfig::MAX_FPS));
            }
        }
        Part::Audio => {
            for (id, m) in &c.micfx {
                m.settings.check().map_err(|e| format!("microphone {:?}: {e}", if m.name.is_empty() { id } else { &m.name }))?;
            }
            for (id, o) in &c.micfx_outputs {
                o.settings.check().map_err(|e| format!("output {:?}: {e}", if o.name.is_empty() { id } else { &o.name }))?;
            }
            for s in &c.micfx_saved {
                s.check().map_err(|e| format!("saved preset {:?}: {e}", s.name))?;
            }
            crate::audio_apps::profiles::check(&c.audio_apps.game_profiles).map_err(|e| format!("game profiles: {e}"))?;
        }
        Part::Games => {
            c.games.war_thunder.check().map_err(|e| format!("War Thunder: {e}"))?;
        }
        Part::Gpu => {}
        Part::Appearance => {}
        Part::Osd => {
            let body = serde_json::to_value(&c.osd).map_err(|e| e.to_string())?;
            let Value::Object(body) = body else {
                return Err("the on-screen display's settings aren't an object".into());
            };
            crate::osd::patched(&crate::osd::OsdConfig::default(), body)?;
        }
        Part::Connections => {
            if let Some(server) = crate::config::openrgb_listed_twice(&c.openrgb) {
                return Err(format!("the OpenRGB server {server} is listed twice"));
            }
            let mut ids = BTreeSet::new();
            for light in &c.network_lights {
                light.check().map_err(|e| format!("network light {:?}: {e}", light.name))?;
                if !ids.insert(&light.id) {
                    return Err(format!("the network light {} is listed twice", light.id));
                }
            }
        }
        Part::Settings => {
            if c.startup.delay_s > crate::config::MAX_STARTUP_DELAY_S {
                return Err(format!("the start-up delay is at most {} seconds", crate::config::MAX_STARTUP_DELAY_S));
            }
        }
    }
    Ok(())
}

/// A profile's fields for one fan channel: the fields a profile may set, with a mode
/// and values a channel takes.
fn check_profile_fan(fields: &serde_json::Map<String, Value>) -> Result<(), String> {
    use crate::profile_settings::FAN_FIELDS;
    if let Some(key) = fields.keys().find(|k| !FAN_FIELDS.contains(&k.as_str())) {
        return Err(format!("a profile sets {}, not {key:?}", FAN_FIELDS.join(", ")));
    }
    if !fields.get("mode").is_some_and(Value::is_string) {
        return Err("mode is missing".into());
    }
    crate::fans::FanConfig::default().patched(fields).map(drop)
}

/// The configuration `parts` of the file would make here, as JSON and read.
pub(super) fn merged(current: &Value, imported: &Imported, parts: &[Part]) -> Result<Config, String> {
    merged_noted(current, imported, parts).map(|(config, _)| config)
}

/// [`merged`], with what [`tidy`] took out, to say.
fn merged_noted(current: &Value, imported: &Imported, parts: &[Part]) -> Result<(Config, Vec<String>), String> {
    let mut value = parts::merge(current, &imported.value, parts, imported.opened.manifest.secrets);
    if !imported.own_backup {
        for own in parts::FROM_HERE_ONLY {
            parts::set(&mut value, own, parts::get(current, own).cloned());
        }
        foreign::keep_here(&mut value, current, imported.untested);
    }
    let mut config: Config = serde_json::from_value(value).map_err(|e| e.to_string())?;
    keep_unreadable(&mut config, lock_free_unreadable(current), imported, parts);
    config.ensure_profiles();
    let mut notes = tidy(&mut config);
    if parts.contains(&Part::Sensors) {
        notes.extend(leave_out_bad(&mut config));
    }
    let here: Config = serde_json::from_value(current.clone()).map_err(|e| e.to_string())?;
    if !imported.own_backup && parts.contains(&Part::Sensors) {
        let off = foreign::power_alerts_off(&mut config, &here);
        if !off.is_empty() {
            notes.push(format!("these alerts come in switched off, as they act on the PC's power: {}", off.join(", ")));
        }
    }
    if !imported.own_backup && parts.contains(&Part::Audio) {
        foreign::microphones_as_here(&mut config, &here);
    }
    unkept::hold_back(&mut config, &here, imported, parts);
    Ok((config, notes))
}

fn lock_free_unreadable(current: &Value) -> Vec<crate::config::Unreadable> {
    current
        .get("unreadable")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// What stays set aside (`unreadable`): this PC's own for the parts not applied,
/// the file's for those applied, but for what a later start would put in place of
/// this PC's fields, a secret, or what this PC has to keep first ([`unkept`]).
fn keep_unreadable(config: &mut Config, mine: Vec<crate::config::Unreadable>, imported: &Imported, parts: &[Part]) {
    let applied = |path: &str| parts::part_of_unreadable(path).is_some_and(|p| parts.contains(&p));
    let from_here = |path: &str| unkept::touches_held_back(path) || parts::touches(path, parts::FROM_HERE_ONLY.into_iter());
    let foreign = |path: &str| from_here(path) || foreign::touches_kept(path, imported.untested);
    let stays_out = |path: &str| parts::touches_protected(path) || !imported.own_backup && foreign(path);
    config.unreadable = mine
        .into_iter()
        .filter(|u| !applied(&u.path))
        .chain(imported.config.unreadable.iter().filter(|u| applied(&u.path) && !stays_out(&u.path)).cloned())
        .collect();
}

/// What links between parts no longer fit: a profile's settings for a profile that
/// isn't there, a GPU preset a profile applies that the card hasn't got, an alert that
/// switches to a profile that isn't there (it switches to none: what it does besides
/// goes on). Returns what to say of the alerts.
fn tidy(config: &mut Config) -> Vec<String> {
    let names: BTreeSet<String> = config.profiles.keys().cloned().collect();
    let mut notes = Vec::new();
    for a in &mut config.alerts {
        if let Some(p) = a.profile.take_if(|p| !names.contains(p)) {
            notes.push(format!("the alert {} switches to no profile: there is no profile {p}", a.name.trim()));
        }
    }
    config.profile_settings.retain(|name, _| names.contains(name));
    let presets = config.gpu.presets.clone();
    for s in config.profile_settings.values_mut() {
        s.gpu.retain(|gpu, preset| {
            preset == candela_gpu::presets::DEFAULT_ID
                || presets.get(gpu).is_some_and(|list| list.iter().any(|p| p.id == *preset))
        });
    }
    config.profile_settings.retain(|_, s| !s.is_empty());
    notes
}

/// Takes out of the file's sensors part what no longer passes its own check (an older
/// alert or calculated sensor this version refuses), so the rest still comes in.
/// Returns what to say.
fn leave_out_bad(config: &mut Config) -> Vec<String> {
    let mut notes = Vec::new();
    config.alerts.retain(|a| {
        let why = a.check().err();
        notes.extend(why.as_ref().map(|e| format!("the alert {} was left out: {e}", a.name.trim())));
        why.is_none()
    });
    config.calculated_sensors.retain(|d| {
        let why = d.check().err();
        notes.extend(why.as_ref().map(|e| format!("the calculated sensor {} was left out: {e}", d.name.trim())));
        why.is_none()
    });
    if let Ok(history) = config.history.clone().checked() {
        config.history = history;
    }
    notes
}

/// What checking a file's parts found.
pub struct Checked {
    /// The parts that pass, with the configuration they make.
    pub ok: Vec<Part>,
    pub refused: BTreeMap<Part, String>,
}

/// Checks `parts` of the file over `current`: each must pass on the configuration
/// all the passing parts make together (an alert may name a profile the file
/// brings), so a part that fails is taken out and the rest checked again.
pub fn check_parts(current: &Value, imported: &Imported, parts: &[Part]) -> Checked {
    let mut refused: BTreeMap<Part, String> = imported
        .unreadable
        .iter()
        .filter(|(p, _)| parts.contains(p))
        .map(|(p, why)| (*p, format!("this version can't read {why}")))
        .collect();
    let mut ok: Vec<Part> = parts.iter().copied().filter(|p| !refused.contains_key(p)).collect();
    for _ in 0..=Part::ALL.len() {
        let config = match merged(current, imported, &ok) {
            Ok(c) => c,
            Err(e) => {
                // Can't happen (each part was read): refuse them all rather than guess.
                for p in ok.drain(..) {
                    refused.insert(p, e.clone());
                }
                break;
            }
        };
        let failed: Vec<(Part, String)> = ok.iter().filter_map(|p| check(*p, &config).err().map(|e| (*p, e))).collect();
        if failed.is_empty() {
            break;
        }
        for (p, why) in failed {
            ok.retain(|x| *x != p);
            refused.insert(p, why);
        }
    }
    Checked { ok, refused }
}

/// What the read answer says of each part.
pub fn view(state: &AppState, imported: &Imported) -> Vec<PartView> {
    let current = lock(&state.config).clone();
    let here = Here::of(state);
    let dir = config_dir(state);
    view_with(&current, &dir, &here, imported)
}

pub fn view_with(current: &Config, dir: &Path, here: &Here, imported: &Imported) -> Vec<PartView> {
    let current_value = serde_json::to_value(current).unwrap_or_default();
    let checked = check_parts(&current_value, imported, &Part::ALL);
    let files_here = files_here(dir);
    let manifest = &imported.opened.manifest;
    Part::ALL
        .into_iter()
        .map(|part| {
            let (usable, skipped) = usable_files(imported, part);
            let theirs: Vec<String> = imported.opened.files_of(part);
            let mine: Vec<String> = files_here.iter().filter(|n| file::part_of_file(n) == Some(part)).cloned().collect();
            // What applying it alone would make.
            let (after, notes) = merged_noted(&current_value, imported, &[part]).unwrap_or_else(|_| (imported.config.clone(), Vec::new()));
            // (Cards and fans go by that: a file's marks aren't taken, nor its saved values.)
            let after_value = matches!(part, Part::Gpu | Part::Fans).then(|| serde_json::to_value(&after).unwrap_or_default());
            let theirs_value = after_value.as_ref().unwrap_or(&imported.value);
            let same_fields = parts::FIELDS.iter().all(|(field, place)| match place {
                parts::Place::In(p) if *p == part => parts::get(&current_value, field) == parts::get(theirs_value, field),
                _ => true,
            });
            // (A file put in by hand here is in the file under its id.)
            let same_files = mine.iter().all(|n| theirs.contains(n))
                && theirs.iter().all(|n| {
                    let (folder, name) = n.split_once('/').unwrap_or(("", n));
                    let bytes = imported.opened.files.get(n).map_or(&[][..], Vec::as_slice);
                    std::fs::read(dir.join(folder).join(name)).ok().as_deref() == Some(bytes)
                        || !dir.join(folder).join(name).exists() && by_hand_here(dir, folder, bytes)
                });
            let pair_again = if part == Part::Connections {
                imported
                    .value
                    .get("network_lights")
                    .and_then(Value::as_array)
                    .map(|lights| {
                        let merged = parts::merge(&current_value, &imported.value, &[Part::Connections], manifest.secrets);
                        let after = merged.get("network_lights").and_then(Value::as_array).cloned().unwrap_or_default();
                        lights
                            .iter()
                            .filter_map(|l| {
                                let id = l.get("id")?;
                                let now = after.iter().find(|a| a.get("id") == Some(id))?;
                                parts::light_needs_pairing(now)
                                    .then(|| l.get("name").and_then(Value::as_str).unwrap_or_default().to_string())
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let mut pair_again = pair_again;
            if part == Part::Connections && !manifest.secrets && parts::mqtt_password_dropped(&current_value, &imported.value) {
                pair_again.push("Home Assistant (MQTT)".to_string());
            }
            PartView {
                id: part.id(),
                holds: parts::things(part, &imported.config, &theirs),
                here: {
                    let mut here = parts::things(part, current, &mine);
                    // (A card's saved values stay as they are, but for a backup's.)
                    here.0.retain(|t| t.kind != "gpu_card" || imported.own_backup);
                    here
                },
                same: same_fields && same_files,
                bytes: manifest.parts.iter().find(|e| e.id == part.id()).map_or(0, |e| e.bytes),
                absent: absent(part, &imported.config, here),
                pair_again,
                left_out: manifest.left_out.iter().filter(|l| l.part == part.id()).cloned().collect(),
                skipped: if usable.len() + skipped.len() > 0 { skipped } else { Vec::new() },
                // (Said where alerts or profiles come from: any part tidies them.)
                notes: if matches!(part, Part::Profiles | Part::Sensors) { notes } else { Vec::new() },
                held: foreign::held(part, imported, current, &after),
                asks_untested: part == Part::Devices && foreign::asks_untested(imported, current),
                addresses: foreign::addresses(part, imported),
                refused: checked.refused.get(&part).cloned(),
                later: later(part, current, &after),
                unkept: !unkept::waiting(&[part], current, &after).is_empty(),
            }
        })
        .collect()
}

/// Whether applying `part` leaves something for Candela's next start: start-up
/// settings, the tray icon turned off, graphics cards' saved values.
fn later(part: Part, current: &Config, theirs: &Config) -> bool {
    match part {
        Part::Settings => current.startup != theirs.startup || (current.tray_icon && !theirs.tray_icon),
        Part::Gpu => current.gpu.saved != theirs.gpu.saved,
        _ => false,
    }
}

fn config_dir(state: &AppState) -> PathBuf {
    state.config_path.parent().unwrap_or(Path::new(".")).to_path_buf()
}

/// The folder files this PC has, as `folder/name`.
fn files_here(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for (folder, _) in FOLDERS {
        let Ok(entries) = std::fs::read_dir(dir.join(folder)) else {
            continue;
        };
        for e in entries.flatten() {
            let Ok(name) = e.file_name().into_string() else {
                continue;
            };
            let full = format!("{folder}/{name}");
            if file::allowed(&full) && e.file_type().is_ok_and(|t| t.is_file()) {
                out.push(full);
            }
        }
    }
    out.sort();
    out
}

/// What applying did.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Applied {
    /// The backup made first.
    pub backup: Option<super::backups::Entry>,
    pub applied: Vec<&'static str>,
    /// Parts refused, with why.
    pub refused: BTreeMap<&'static str, String>,
    /// Files that weren't written, with why.
    pub skipped: Vec<String>,
    /// Parts that leave something for Candela's next start.
    pub later: Vec<&'static str>,
    /// Parts that brought something that counts in full once it is kept here ([`unkept`]).
    pub unkept: Vec<&'static str>,
    /// "Apply at start" is on in the file and stays off here: Candela switched it off after
    /// crashes.
    pub start_stays_off: bool,
    /// What following the change said (a device that didn't take an option).
    pub notes: Vec<String>,
}

/// Applies `parts` of the file. The current setup is kept as a backup first (`why`);
/// when that fails, nothing is applied.
/// `restoring` names the backup being restored: pruning keeps it.
pub fn apply(state: &Arc<AppState>, imported: &Imported, parts: &[Part], why: file::Why, restoring: Option<&str>) -> Result<Applied, String> {
    let current_value = serde_json::to_value(&*lock(&state.config)).map_err(|e| e.to_string())?;
    let checked = check_parts(&current_value, imported, parts);
    let mut out = Applied {
        refused: checked.refused.iter().map(|(p, w)| (p.id(), w.clone())).collect(),
        ..Default::default()
    };
    if checked.ok.is_empty() {
        return Ok(out);
    }
    let (backup, made) = super::backups::make_keeping(state, why, restoring)
        .map_err(|e| format!("the current setup couldn't be backed up first, so nothing was changed: {e}"))?;
    out.backup = Some(backup);
    let keep = Keep::new(imported, &made);
    let ok = checked.ok;
    // Wave Link's client writes its settings back while it runs: it stops first,
    // and starts again with the new ones.
    if ok.contains(&Part::Audio) {
        state.wavelink.shutdown();
    }
    let dir = config_dir(state);
    for part in &ok {
        write_files(state, &dir, imported, *part, &keep, &mut out.skipped);
    }
    let start_locked = crate::gpu::start_guard::locked_out(state);
    let old = {
        // The profile lock before the configuration's (see `state.rs`).
        let _ps = lock(&state.profile);
        let mut cfg = lock(&state.config);
        let now = serde_json::to_value(&*cfg).map_err(|e| e.to_string())?;
        let (mut new, tidied) = merged_noted(&now, imported, &ok)?;
        out.notes.extend(tidied);
        if ok.contains(&Part::Gpu) && start_locked {
            // Only the user turns it on again, on the Performance page.
            let (start, sleep) = (cfg.gpu.apply_at_start, cfg.gpu.apply_after_sleep);
            out.start_stays_off = new.gpu.apply_at_start && !start || new.gpu.apply_after_sleep && !sleep;
            (new.gpu.apply_at_start, new.gpu.apply_after_sleep) = (start, sleep);
            new.unreadable.retain(|u| !unkept::touches_switches(&u.path));
        }
        std::mem::replace(&mut *cfg, new)
    };
    state.save_config();
    if !state.flush_config() {
        out.notes.push("the settings couldn't be written to disk yet: Candela keeps trying by itself".into());
    }
    let new = lock(&state.config).clone();
    if new.pairing_code != old.pairing_code {
        // As with a new code: live connections the other one let in end.
        state.live_ends[0].fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }
    out.later = ok.iter().filter(|p| later(**p, &old, &new)).map(|p| p.id()).collect();
    out.unkept = unkept::waiting(&ok, &old, &new).iter().map(|p| p.id()).collect();
    follow(state, &ok, &old, &new, &mut out.notes);
    out.applied = ok.iter().map(|p| p.id()).collect();
    tracing::info!("setup: applied {} from a file ({:?})", out.applied.join(", "), why);
    Ok(out)
}

/// What of this PC's folder files an import or a restore may remove: only what the
/// backup made just before holds, as a file that passes the checks, so restoring that
/// backup brings it back. What the file left out on purpose, what it holds and the
/// checks refused, and what the backup couldn't carry (a picture over its limits, a
/// script adapter, which no import writes) stay.
struct Keep<'a> {
    /// In the backup.
    backed_up: BTreeSet<&'a str>,
    /// Left out by the file or the backup, or refused in the file.
    stays: BTreeSet<String>,
}

impl<'a> Keep<'a> {
    fn new(imported: &'a Imported, backup: &'a file::Manifest) -> Self {
        let mut stays: BTreeSet<String> = imported.opened.manifest.left_out.iter().chain(&backup.left_out).map(|l| l.file.clone()).collect();
        for (name, bytes) in &imported.opened.files {
            if file::part_of_file(name).is_some() && check_file(Some(&imported.opened), name, bytes).is_err() {
                stays.insert(name.clone());
            }
        }
        Keep { backed_up: backup.files.iter().map(|f| f.name.as_str()).collect(), stays }
    }

    /// Whether this PC's `name` (`adapters/x.json`), in `dir`, may go.
    fn may_go(&self, dir: &Path, name: &str) -> bool {
        if self.stays.contains(name) || !self.backed_up.contains(name) {
            return false;
        }
        if name.starts_with("pictures/") {
            // (With its details, or neither: see `file::build_from`.)
            return true;
        }
        let (folder, here) = name.split_once('/').unwrap_or(("", name));
        files::read_regular(&dir.join(folder).join(here), 16 << 20).is_ok_and(|bytes| check_file(None, name, &bytes).is_ok())
    }
}

/// Writes the folder files of `part`: the file's, checked, in place of this PC's
/// (but for those `keep` keeps).
fn write_files(state: &AppState, dir: &Path, imported: &Imported, part: Part, keep: &Keep, skipped: &mut Vec<String>) {
    let (usable, bad) = usable_files(imported, part);
    skipped.extend(bad);
    let secrets = imported.opened.manifest.secrets;
    for (folder, p) in FOLDERS {
        if p != part {
            continue;
        }
        let folder_dir = dir.join(folder);
        if folder == "pictures" {
            write_pictures(state, dir, imported, &usable, keep, skipped);
            continue;
        }
        if folder == "sounds" {
            write_sounds(state, dir, imported, &usable, keep, skipped);
            continue;
        }
        if let Err(e) = files::check_dir(&folder_dir) {
            skipped.push(format!("{folder}: {e}"));
            continue;
        }
        let wanted: BTreeSet<String> = usable
            .iter()
            .filter_map(|n| n.strip_prefix(&format!("{folder}/")).map(str::to_string))
            .collect();
        // This PC's files the file doesn't have go, if the backup brings them back.
        for here in files_here(dir).into_iter().filter_map(|n| n.strip_prefix(&format!("{folder}/")).map(str::to_string)) {
            let full = format!("{folder}/{here}");
            let keep_secret = folder == "adapters" && here == PUSH_TOKENS && !secrets;
            if !wanted.contains(&here)
                && !keep_secret
                && keep.may_go(dir, &full)
                && let Err(e) = files::remove(&folder_dir.join(&here))
            {
                skipped.push(format!("{full}: can't be removed: {e}"));
            }
        }
        for name in &wanted {
            let full = format!("{folder}/{name}");
            let mut bytes = imported.opened.files[&full].clone();
            if folder == "adapters" && name != PUSH_TOKENS && !secrets {
                bytes = with_token_of(&folder_dir.join(name), bytes);
            }
            if folder == "adapters" && name == PUSH_TOKENS && !secrets {
                continue;
            }
            if !folder_dir.join(name).exists() && by_hand_here(dir, folder, &bytes) {
                // The file went into the setup file under its id, from another name here.
                continue;
            }
            if let Err(e) = files::write(&folder_dir.join(name), &bytes) {
                skipped.push(format!("{full}: {e}"));
            }
        }
    }
}

/// Whether `folder` of `dir` has a file put in by hand under a name a setup file can't
/// hold, with `bytes` in it (`file::build_from` takes it as `<its id>.json`).
fn by_hand_here(dir: &Path, folder: &str, bytes: &[u8]) -> bool {
    let Ok(entries) = std::fs::read_dir(dir.join(folder)) else {
        return false;
    };
    entries.flatten().any(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        !file::allowed(&format!("{folder}/{name}"))
            && e.file_type().is_ok_and(|t| t.is_file())
            && files::read_regular(&e.path(), 1 << 20).is_ok_and(|mine| mine == bytes)
    })
}

/// An adapter's file from a file without secrets, with this PC's own push token
/// for it when this PC's file of that name has one.
fn with_token_of(path: &Path, bytes: Vec<u8>) -> Vec<u8> {
    let Ok(mine) = files::read_regular(path, 1 << 20) else {
        return bytes;
    };
    let Some(token) = serde_json::from_slice::<Value>(&mine).ok().and_then(|v| v.get("token").cloned()) else {
        return bytes;
    };
    let Ok(mut v) = serde_json::from_slice::<Value>(&bytes) else {
        return bytes;
    };
    let Some(obj) = v.as_object_mut() else {
        return bytes;
    };
    if obj.contains_key("token") {
        return bytes;
    }
    obj.insert("token".into(), token);
    serde_json::to_vec_pretty(&v).unwrap_or(bytes)
}

fn write_pictures(state: &AppState, dir: &Path, imported: &Imported, usable: &[String], keep: &Keep, skipped: &mut Vec<String>) {
    let pics = &state.pictures;
    let mut wanted = BTreeSet::new();
    for name in usable.iter().filter(|n| !n.ends_with(".json")) {
        let stem = name.trim_start_matches("pictures/");
        let Some((id, _)) = stem.rsplit_once('.') else {
            continue;
        };
        let info: crate::lcd::pictures::PictureInfo = match imported
            .opened
            .files
            .get(&format!("pictures/{id}.json"))
            .and_then(|b| serde_json::from_slice(b).ok())
        {
            Some(i) => i,
            None => continue,
        };
        wanted.insert(id.to_string());
        if let Err(e) = pics.put(id, &info.name, info.created, &imported.opened.files[name]) {
            skipped.push(format!("{name}: {e}"));
        }
    }
    for info in pics.list() {
        let file = format!("pictures/{}.{}", info.id, info.format.extension());
        if !wanted.contains(&info.id)
            && keep.may_go(dir, &file)
            && let Err(e) = pics.remove(&info.id)
        {
            skipped.push(format!("{file}: can't be removed: {e}"));
        }
    }
}

/// The user's sounds: this PC's go first, so the file's have room.
fn write_sounds(state: &AppState, dir: &Path, imported: &Imported, usable: &[String], keep: &Keep, skipped: &mut Vec<String>) {
    let id_of = |name: &String| Some(name.strip_prefix("sounds/")?.strip_suffix(".wav")?.to_string());
    let wanted: BTreeSet<String> = usable.iter().filter_map(id_of).collect();
    for here in state.sounds.list() {
        let file = format!("sounds/{}.wav", here.id);
        if !wanted.contains(&here.id)
            && keep.may_go(dir, &file)
            && let Err(e) = state.sounds.remove(&here.id)
        {
            skipped.push(format!("{file}: can't be removed: {e}"));
        }
    }
    for id in &wanted {
        let file = format!("sounds/{id}.wav");
        if let Err(e) = state.sounds.put(id, &imported.opened.files[&file]) {
            skipped.push(format!("{file}: {e}"));
        }
    }
}

/// Makes the running service follow the applied parts, as each part's own routes
/// do after they save (see the design note, "Applying").
pub fn follow(state: &Arc<AppState>, parts: &[Part], old: &Config, new: &Config, notes: &mut Vec<String>) {
    let has = |p: Part| parts.contains(&p);
    let mut rescan = false;
    if has(Part::Lighting) {
        state.set_fps(state.overrides.fps(new));
        lock(&state.engine).set_master_brightness(new.brightness);
        lock(&state.signals).set_thresholds(new.thresholds.clone());
        crate::session_events::apply_dim(state);
    }
    if has(Part::Devices) {
        crate::components::reload(state);
        follow_devices(state, old, new, notes);
        lock(&state.engine).set_output_curves(new.devices.iter().map(|(id, d)| (id.clone(), d.output)));
        rescan = true;
    }
    if has(Part::Connections) {
        rescan |= old.openrgb != new.openrgb || old.network_lights != new.network_lights;
        crate::mqtt::apply(state);
    }
    if rescan {
        notes.extend(state.rescan());
        state.rebuild_engine();
    }
    if has(Part::Devices) && (old.hid != new.hid || old.experimental_drivers != new.experimental_drivers)
        || has(Part::Sensors) && old.sensors != new.sensors
    {
        crate::monitor::spawn(Arc::clone(state));
    }
    if has(Part::Profiles)
        && let Err(e) = state.activate_profile(&new.active_profile)
    {
        notes.push(e);
    }
    if has(Part::Profiles) || has(Part::Games) {
        crate::profiles::spawn(Arc::clone(state));
    }
    if has(Part::Profiles) || has(Part::Fans) || has(Part::Devices) {
        crate::fans::tick(state);
    }
    if has(Part::Profiles) || has(Part::Gpu) {
        crate::gpu::profile::changed(state);
    }
    if has(Part::Sensors) {
        state.broadcast_json(&json!({ "type": "dashboards" }));
    }
    if has(Part::Screens) {
        let ids: Vec<String> = state.lcds.snapshot().into_iter().map(|l| l.info.id).collect();
        for id in &ids {
            let s = new.lcd(id);
            if !s.enabled {
                state.lcds.stop(id);
            } else {
                state.lcds.update_settings(id, &s);
            }
        }
        notes.extend(state.rescan_lcds());
        lock(&state.screen).set_settings(new.screen.capture_settings());
    }
    if has(Part::Audio) {
        state.audio.set_settings(&new.audio);
        crate::wavelink::sync(state);
        crate::micfx::sync(state);
        crate::mixes::apply(state);
        state.audio_apps.poke();
    }
    if has(Part::Games) {
        state.chroma.apply(&new.games.game_lighting());
        crate::games::spawn_all(state);
    }
    if has(Part::Appearance) {
        state.themes.touched();
        crate::themes::api::themes_changed(state);
        crate::themes::api::appearance_changed_now(state);
    }
    if has(Part::Osd) {
        crate::osd::apply(state);
    }
    if has(Part::Settings) {
        crate::logging::set_debug(new.developer.debug_log);
        if let Err(e) = crate::logging::set_console(new.developer.console) {
            notes.push(e);
        }
        if new.tray_icon && !old.tray_icon {
            crate::tray::ensure_app();
        }
        let ask = new.updates.check
            && (!old.updates.check || new.updates.channel != old.updates.channel);
        if ask {
            state.updates.request_check();
        }
    }
}

/// Running devices whose driver options, setup or zone sizes changed get them as
/// their own routes give them, on the device's thread.
fn follow_devices(state: &AppState, old: &Config, new: &Config, notes: &mut Vec<String>) {
    let running: Vec<String> = state.devices.snapshot().into_iter().map(|d| d.info.id).collect();
    let mut reopen = Vec::new();
    for id in running {
        let (a, b) = (old.device(&id), new.device(&id));
        if loses_what_opening_set(&a, &b) {
            reopen.push((id.clone(), b.enabled));
        }
        let keys: BTreeSet<&String> = a.options.keys().chain(b.options.keys()).collect();
        for key in keys {
            if a.options.get(key) != b.options.get(key)
                && let Err(e) = state.devices.set_option(&id, key, b.options.get(key).cloned(), false)
            {
                notes.push(format!("{id}: option {key}: {e}"));
            }
        }
        if a.setup != b.setup
            && let Some(setup) = &b.setup
            && let Err(e) = state.devices.set_setup(&id, setup)
        {
            notes.push(format!("{id}: its setup: {e:?}"));
        }
        for (zone, leds) in &b.zone_sizes {
            if a.zone_sizes.get(zone) != Some(leds)
                && let Err(e) = state.devices.resize_zone(&id, *zone, *leds)
            {
                notes.push(format!("{id}: zone {zone}: {e}"));
            }
        }
    }
    // A setup or an LED count the restored settings don't have is only gone once the
    // device is opened again, as they are applied at opening: closed here, after
    // everything else, the rescan that follows opens each afresh.
    for (id, enabled) in reopen.into_iter().filter(|(_, enabled)| *enabled) {
        if let Err(e) = state.devices.close_to_reconnect(&id, enabled) {
            notes.push(format!("{id}: {e}"));
        }
    }
}

/// Whether the restored settings `b` of a device drop its setup or an LED count that
/// `a` had: what only opening it again takes away.
fn loses_what_opening_set(a: &crate::config::DeviceSettings, b: &crate::config::DeviceSettings) -> bool {
    a.setup.is_some() && b.setup.is_none() || a.zone_sizes.keys().any(|zone| !b.zone_sizes.contains_key(zone))
}
