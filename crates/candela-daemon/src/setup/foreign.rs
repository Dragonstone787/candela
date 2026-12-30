//! What a setup file from elsewhere (anything but one of this PC's own backups) doesn't
//! decide here, and what the review names of it. Such a file may come from another PC,
//! with other memory, another board and other devices, or from anybody:
//!
//! - whether the Home Assistant link is on and what it may control stay this PC's; a link
//!   that is on here goes only to the server it went to;
//! - this PC's switches for memory lighting, for listening at all and for microphones in
//!   layers stay, and a microphone comes in as what the sound signals listen to only when
//!   this PC listens to it;
//! - an alert that switches the PC off or puts it to sleep comes in switched off, unless
//!   this PC has the very same one on;
//! - untested drivers come on only when the user ticks that apart ([`Imported::untested`]).
//!
//! The review also names every address the file would reach: the Home Assistant server,
//! OpenRGB servers, network lights, and games that reach another computer or a share.
//! A backup of this PC, restored here, comes back as it was.

use super::apply::Imported;
use super::parts::{self, Part};
use crate::alerts::PowerAction;
use crate::config::Config;
use serde::Serialize;
use serde_json::{Value, json};

/// This PC's own, whatever a file from elsewhere says.
pub const KEPT_HERE: [&str; 5] = ["/mqtt/enabled", "/mqtt/control", "/smbus", "/audio/enabled", "/audio/layer_inputs"];
/// Taken from a file from elsewhere only when the user ticks it.
pub const UNTESTED: &str = "/experimental_drivers";

/// Where the Home Assistant link goes, and whom it trusts there.
fn broker(v: &Value) -> [Option<&Value>; 4] {
    ["/mqtt/host", "/mqtt/port", "/mqtt/tls", "/mqtt/ca_file"].map(|f| parts::get(v, f))
}

/// Puts this PC's own fields back into `value` (what a file from elsewhere makes over
/// `current`, both as JSON).
pub fn keep_here(value: &mut Value, current: &Value, untested: bool) {
    for field in KEPT_HERE {
        parts::set(value, field, parts::get(current, field).cloned());
    }
    if !untested {
        parts::set(value, UNTESTED, parts::get(current, UNTESTED).cloned());
    }
    if parts::get(value, "/mqtt/enabled") == Some(&Value::Bool(true)) && broker(value) != broker(current) {
        parts::set(value, "/mqtt/enabled", Some(Value::Bool(false)));
    }
}

/// Whether a field set aside in a file from elsewhere (`unreadable`) at `path` would
/// come into place over what stays this PC's, or where the link goes.
pub fn touches_kept(path: &str, untested: bool) -> bool {
    let mut fields: Vec<&str> = KEPT_HERE.to_vec();
    fields.extend(["/mqtt", "/alerts", "/audio/sources"]);
    if !untested {
        fields.push(UNTESTED);
    }
    parts::touches(path, fields.into_iter())
}

/// Whether an alert switches the PC off or puts it to sleep.
fn powers_off(a: &crate::alerts::AlertRule) -> bool {
    a.enabled && a.power != PowerAction::None
}

/// Switches off in `config` (with the file's alerts) the alerts that act on the PC's
/// power, but for those this PC (`here`) has on as they are (the profile they switch to
/// aside: an import may take that out). Returns their names.
pub fn power_alerts_off(config: &mut Config, here: &Config) -> Vec<String> {
    let bare = |a: &crate::alerts::AlertRule| crate::alerts::AlertRule { profile: None, ..a.clone() };
    let mut names = Vec::new();
    for a in config.alerts.iter_mut().filter(|a| powers_off(a)) {
        if !here.alerts.iter().any(|h| bare(h) == bare(a)) {
            a.enabled = false;
            names.push(a.name.trim().to_string());
        }
    }
    names
}

/// A microphone the file's sound signals listen to comes in only when this PC listens to
/// it already; without any source left, this PC's stay.
pub fn microphones_as_here(config: &mut Config, here: &Config) {
    config.audio.sources.retain(|s| !s.is_input() || here.audio.sources.contains(s));
    if config.audio.sources.is_empty() {
        config.audio.sources = here.audio.sources.clone();
    }
}

/// Something of a part that stays as it is here, for the review.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Held {
    /// `home_assistant`, `memory_lighting` or `microphones`. (Alerts switched off are
    /// among the part's notes.)
    pub what: &'static str,
}

/// What of `part` stays as it is here although the file has it otherwise (`after`: what
/// applying the part alone makes over `current`).
pub fn held(part: Part, imported: &Imported, current: &Config, after: &Config) -> Vec<Held> {
    if imported.own_backup {
        return Vec::new();
    }
    let file = &imported.config;
    let mut out = Vec::new();
    let mut add = |what| out.push(Held { what });
    match part {
        Part::Connections if (file.mqtt.enabled, &file.mqtt.control) != (after.mqtt.enabled, &after.mqtt.control) => {
            add("home_assistant");
        }
        Part::Devices if !same_memory(&file.smbus, &current.smbus) => add("memory_lighting"),
        Part::Audio
            if file.audio.layer_inputs && !current.audio.layer_inputs
                || file.audio.sources.iter().any(|s| s.is_input() && !after.audio.sources.contains(s))
                || file.audio.enabled && !current.audio.enabled && file.audio.sources.iter().any(|s| s.is_input()) =>
        {
            add("microphones");
        }
        _ => {}
    }
    out
}

/// Whether two PCs drive the same memory and controllers.
fn same_memory(a: &candela_smbus::SmbusSettings, b: &candela_smbus::SmbusSettings) -> bool {
    (&a.trusted_ene_versions, &a.dram_lighting) == (&b.trusted_ene_versions, &b.dram_lighting)
}

/// Whether the file has untested drivers on where this PC has them off: the review asks.
pub fn asks_untested(imported: &Imported, current: &Config) -> bool {
    !imported.own_backup && imported.config.experimental_drivers && !current.experimental_drivers
}

/// An address a part of the file reaches, for the review.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Address {
    /// `home_assistant`, `openrgb`, `light`, `war_thunder` or `adapter`.
    pub kind: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The address, or for a game what it reaches (as the games' own import says it).
    pub address: String,
}

/// Every address `part` of the file reaches beyond this PC, or might.
pub fn addresses(part: Part, imported: &Imported) -> Vec<Address> {
    let c = &imported.config;
    let mut out = Vec::new();
    let mut add = |kind, name: &str, address: String| out.push(Address { kind, name: name.trim().to_string(), address });
    match part {
        Part::Connections => {
            if !c.mqtt.host.trim().is_empty() {
                add("home_assistant", "", format!("{}:{}", c.mqtt.host.trim(), c.mqtt.port));
            }
            for s in &c.openrgb {
                add("openrgb", "", format!("{}:{}", s.host.trim(), s.port));
            }
            for l in &c.network_lights {
                add("light", &l.name, l.host.trim().to_string());
            }
        }
        Part::Games => {
            let wt = &c.games.war_thunder;
            for why in crate::shared_files::reaches_out(&json!({ "url": wt.url, "path": wt.game_logs })) {
                add("war_thunder", "", why);
            }
            for name in imported.opened.files_of(Part::Games) {
                let Some(stem) = name.strip_prefix("adapters/").and_then(|n| n.strip_suffix(".json")) else {
                    continue;
                };
                let Ok(v) = serde_json::from_slice::<Value>(&imported.opened.files[&name]) else {
                    continue;
                };
                let shown = v.get("name").and_then(Value::as_str).unwrap_or(stem).to_string();
                for why in crate::shared_files::reaches_out(&v) {
                    add("adapter", &shown, why);
                }
            }
        }
        _ => {}
    }
    out
}
