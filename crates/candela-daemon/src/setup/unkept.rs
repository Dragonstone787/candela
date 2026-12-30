//! What a setup file brings that has to be kept at this PC before it counts in full. An
//! import puts everything on at once and nobody is asked about each value, so a file from
//! another PC (or one anybody changed) must not lead to values nobody tried here:
//!
//! - **Graphics cards**: the values "Apply at start" and "Apply again after sleep" write are
//!   those the user applied and kept here (`gpu.saved`). A file never replaces them. Where
//!   its values differ they come in as a preset of the card, not kept: applied and kept once
//!   on the Performance page, they are this PC's saved values, and the switches (which come
//!   from the file as they are) act on them. Presets a file brings don't count as kept
//!   either.
//! - **Fans**: what this PC didn't have yet runs carefully until it is kept on the Cooling
//!   page ([`crate::fans::unkept`]). A port this PC has as a pump stays one, and a file
//!   doesn't allow a fan to stop.
//!
//! A backup of this PC, restored here, comes back as it was: what it had kept was kept here.

use super::apply::Imported;
use super::parts::Part;
use crate::config::Config;
use candela_gpu::presets::{self, GpuPreset};
use serde_json::{Value, json};

/// The name of the preset a card's saved values from a file become.
pub const PRESET: &str = "Imported";
/// The options of controllers that can't tell a pump from a fan (`port1_drives`), and what
/// a port with a pump has.
const DRIVES: (&str, &str) = ("_drives", "Pump");
/// The options that let a port's fans stop.
const MAY_STOP: &str = "_may_stop";
/// Where what is held back is in the configuration (`*`: any one step).
const HELD_BACK: [&str; 7] =
    ["/gpu", "/fans", "/fan_curves", "/fan_safety", "/calculated_sensors", "/profile_settings/*/fans", "/devices/*/options"];
/// What only the user turns on again once the start guard switched it off.
const SWITCHES: [&str; 2] = ["/gpu/apply_at_start", "/gpu/apply_after_sleep"];

/// Whether an entry a file set aside (`unreadable`) at `path` holds, is inside or would
/// replace something that is held back. A later start would put it back in place, and
/// nobody looks at it then: such an entry stays out.
pub fn touches_held_back(path: &str) -> bool {
    HELD_BACK.iter().any(|h| on_one_way(h, path))
}

/// The same for the switches of what is applied at start.
pub fn touches_switches(path: &str) -> bool {
    SWITCHES.iter().any(|s| on_one_way(s, path))
}

/// Whether one of the two is the other, or inside it.
fn on_one_way(place: &str, path: &str) -> bool {
    place.split('/').zip(path.trim_end_matches('/').split('/')).all(|(a, b)| a == "*" || a == b)
}

/// Holds back in `config` (the setup `parts` of the file make over `here`) what this PC has
/// to keep first.
pub fn hold_back(config: &mut Config, here: &Config, imported: &Imported, parts: &[Part]) {
    let own = imported.own_backup;
    if parts.contains(&Part::Gpu) && !own {
        presets_not_kept(config, here);
        saved_as_presets(config, here);
    }
    if parts.contains(&Part::Devices) && !own {
        ports_as_here(config, here);
    }
    // (Calculated sensors are what a curve may follow.)
    if [Part::Fans, Part::Profiles, Part::Sensors].iter().any(|p| parts.contains(p)) {
        let known: &[&Config] = if own { &[here, &imported.config] } else { &[here] };
        crate::fans::unkept::mark(config, known);
    }
}

/// The parts of `parts` that bring something this PC has to keep first, of `new` over
/// `old`.
pub fn waiting(parts: &[Part], old: &Config, new: &Config) -> Vec<Part> {
    let fans = crate::fans::unkept::any(new);
    parts
        .iter()
        .copied()
        .filter(|p| match p {
            Part::Fans | Part::Profiles | Part::Sensors => {
                fans && (old.fans != new.fans
                    || old.fan_safety != new.fan_safety
                    || old.fan_curves != new.fan_curves
                    || old.profile_settings != new.profile_settings)
            }
            Part::Gpu => new.gpu.presets.iter().any(|(id, list)| {
                let had = old.gpu.presets.get(id);
                list.iter().any(|p| p.kept == Some(false) && !had.is_some_and(|l| l.contains(p)))
            }),
            _ => false,
        })
        .collect()
}

/// Presets from a file don't count as applied and kept, whatever the file says: anybody may
/// have made or changed it, and what goes by the mark puts them on the card with nobody to
/// undo it. They have to be applied here first, unless this PC has the same one already.
fn presets_not_kept(config: &mut Config, here: &Config) {
    for (id, list) in &mut config.gpu.presets {
        for p in list.iter_mut() {
            match here.gpu.presets.get(id).and_then(|l| l.iter().find(|m| m.id == p.id && m.values == p.values)) {
                // (With the driver and card it was kept with here, too.)
                Some(mine) => (p.kept, p.made) = (mine.kept, mine.made.clone()),
                None => p.kept = Some(false),
            }
        }
    }
}

/// The values the user kept here stay the saved ones; the file's, where they differ, become
/// a preset of the card. (One more than a card takes otherwise, when it is full: they would
/// be lost.)
fn saved_as_presets(config: &mut Config, here: &Config) {
    let saved = std::mem::replace(&mut config.gpu.saved, here.gpu.saved.clone());
    let made = std::mem::replace(&mut config.gpu.made, here.gpu.made.clone());
    for (id, values) in saved {
        let list = config.gpu.presets.entry(id.clone()).or_default();
        if !values.is_empty() && here.gpu.saved.get(&id) != Some(&values) && !list.iter().any(|p| p.values == values) {
            let taken = |name: &str| list.iter().any(|p| p.name.to_lowercase() == name.to_lowercase());
            let name = (1..)
                .map(|n| if n == 1 { PRESET.to_string() } else { format!("{PRESET} {n}") })
                .find(|n| !taken(n))
                .expect("an unused name");
            let new = GpuPreset {
                id: presets::new_id(&name, list),
                name,
                values,
                made: made.get(&id).cloned(),
                kept: Some(false),
            };
            list.push(new);
        }
        if list.is_empty() {
            config.gpu.presets.remove(&id);
        }
    }
}

/// What a port drives is this PC's: one the user marked as a pump here stays one, and its
/// fans may only stop where the user allowed that here.
fn ports_as_here(config: &mut Config, here: &Config) {
    for (id, mine) in &here.devices {
        for (key, value) in &mine.options {
            if key.ends_with(DRIVES.0) && value == DRIVES.1 {
                config.devices.entry(id.clone()).or_default().options.insert(key.clone(), json!(DRIVES.1));
            }
        }
    }
    for (id, theirs) in &mut config.devices {
        theirs.options.retain(|key, value| {
            let allowed = || here.devices.get(id).and_then(|d| d.options.get(key)) == Some(&Value::Bool(true));
            !key.ends_with(MAY_STOP) || *value != Value::Bool(true) || allowed()
        });
    }
}
