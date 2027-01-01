//! The settings in a problem report: a line for each that isn't Candela's default.
//! Numbers, switches and choices from a list show; every text needs a rule here that
//! says what of it does. A text without one is hidden, and a test (`plant.rs` reads
//! the places from the configuration's own type) fails until somebody decides.

use super::mask::{Kind, Masks};
use crate::config::Config;
use serde_json::Value;

/// What of a text shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// One of Candela's own words (a choice, a colour, a key): as it is, if it looks
    /// like one.
    Word,
    /// An id Candela made (of a device, a sensor, a graphics card), without the serial
    /// numbers in it.
    Id,
    /// Only that it's the user's own, and which it is.
    Hidden(Kind),
    /// An address: of this PC as it is, any other hidden, with its port.
    Address,
    /// A file or folder: Candela's own and the system's.
    Path,
    /// A program: those Candela knows (its own, other lighting programs).
    Program,
    /// Not even that: how many entries it has.
    Count,
}

use Show::*;
const NAME: Show = Hidden(Kind::Name);
const SECRET: Show = Hidden(Kind::Secret);
const SERIAL: Show = Hidden(Kind::Serial);
const ACCOUNT: Show = Hidden(Kind::Account);

/// Every text and every choice of the configuration by its place (`*`: any key or
/// index), or the part it is in with [`Count`].
const TEXTS: &[(&str, Show)] = &[
    ("/active_profile", NAME),
    // What the user wrote and drew, big, and rarely what a problem is about.
    ("/alerts", Count),
    ("/alerts_offered/*", Word),
    ("/appearance/accent", Word),
    ("/appearance/dark", NAME),
    ("/appearance/dark_from", Word),
    ("/appearance/density", Word),
    ("/appearance/exact", Count),
    ("/appearance/language", Word),
    ("/appearance/light", NAME),
    ("/appearance/light_from", Word),
    ("/appearance/mode", Word),
    ("/appearance/parts", Count),
    ("/audio/sources", Count),
    // Programs by their files, and the games' names.
    ("/audio_apps/game_profiles", Count),
    ("/audio_apps/programs", Count),
    ("/bind", Address),
    ("/calculated_sensors", Count),
    ("/dashboards", Count),
    ("/devices/*/board/form", Word),
    ("/devices/*/board/screen", Word),
    ("/devices/*/hand_to/app", Word),
    ("/devices/*/hand_to/parts/*", Id),
    ("/devices/*/headers_with_board/*", Id),
    ("/devices/*/link", Id),
    ("/devices/*/mount/board", Id),
    ("/devices/*/mount/slot", Id),
    ("/devices/*/name", NAME),
    ("/devices/*/options/*", Word),
    ("/devices/*/output/gamma", Word),
    ("/devices/*/parts", Count),
    ("/devices/*/setup", Count),
    ("/devices/*/sleep", Count),
    ("/devices/*/still_shows", Word),
    ("/fan_curves/*/combine", Word),
    ("/fan_curves/*/id", Id),
    ("/fan_curves/*/name", NAME),
    ("/fan_curves/*/sensors/*", Id),
    ("/fan_measured", Count),
    ("/fans/*/*/before_profile/mode", Word),
    ("/fans/*/*/before_profile/preset", Word),
    ("/fans/*/*/combine", Word),
    ("/fans/*/*/connected", Word),
    ("/fans/*/*/curve", Id),
    ("/fans/*/*/curves/*", Id),
    ("/fans/*/*/label", NAME),
    ("/fans/*/*/mode", Word),
    ("/fans/*/*/on_exit", Word),
    ("/fans/*/*/preset", Word),
    ("/fans/*/*/sensor", Id),
    ("/fans/*/*/sensors/*", Id),
    ("/games/auto_profiles/*/device/name", NAME),
    ("/games/auto_profiles/*/device/usb", Id),
    ("/games/auto_profiles/*/pause_devices/*", Id),
    ("/games/auto_profiles/*/process", Program),
    ("/games/auto_profiles/*/profile", NAME),
    ("/games/auto_profiles/*/switch_to", NAME),
    ("/games/auto_profiles/*/time/days/*", Word),
    ("/games/auto_profiles/*/time/from", Word),
    ("/games/auto_profiles/*/time/to", Word),
    ("/games/chroma/blocked", Count),
    // Programs with their arguments, which can hold anything.
    ("/games/companions", Count),
    ("/games/lighting/order/*", Word),
    // Older versions kept Star Citizen's telemetry passphrase: hidden should one turn up.
    ("/games/star_citizen/passphrase", SECRET),
    ("/games/war_thunder/game_logs", Path),
    ("/games/war_thunder/hud_patterns", Count),
    ("/games/war_thunder/player_name", ACCOUNT),
    ("/games/war_thunder/url", Address),
    ("/gpu/made/*/card", Id),
    ("/gpu/made/*/driver", Word),
    ("/gpu/made/*/ids", Id),
    ("/gpu/presets", Count),
    ("/gpu_board_sensors", Count),
    ("/graphics_cards/names/*/model", Word),
    ("/graphics_cards/names/*/name", NAME),
    ("/graphics_cards/order/*", Id),
    ("/history/excluded/*", Id),
    ("/history/readings/*", Id),
    // What it does; the profile, look or card it does it with is the user's own.
    ("/hotkeys/*/device", NAME),
    ("/hotkeys/*/do", NAME),
    ("/hotkeys/*/do/action", Word),
    ("/hotkeys/*/id", Id),
    ("/hotkeys/*/key", Word),
    ("/idle/locked/action", Word),
    ("/idle/screen_off/action", Word),
    ("/keyboard/layouts/*/base", Id),
    ("/keyboard/layouts/*/id", Id),
    ("/keyboard/layouts/*/language", Word),
    ("/keyboard/layouts/*/letters", Id),
    ("/keyboard/layouts/*/name", NAME),
    ("/keyboard/layouts/*/swaps", Count),
    ("/keyboard/layouts/*/took_out", Count),
    ("/lcd_patched_firmware", Count),
    ("/lcds/*/hw_monitor/layout", Word),
    ("/lcds/*/hw_monitor/slots", Count),
    ("/lcds/*/layout", Count),
    ("/lcds/*/lighting/from", Id),
    ("/lcds/*/mode", Word),
    ("/lcds/*/options/*", Word),
    ("/lcds/*/rules", Count),
    ("/lcds/*/turn/layouts", Count),
    ("/lighting_library", Count),
    ("/animation_library", Count),
    ("/micfx/*/name", NAME),
    ("/micfx/*/settings/eq/bands/*/type", Word),
    ("/micfx/*/settings/gate/mode", Word),
    ("/micfx/*/settings/noise/mode", Word),
    ("/micfx_outputs/*/name", NAME),
    ("/micfx_outputs/*/settings/eq/bands/*/type", Word),
    ("/micfx_saved", Count),
    ("/mixes/cable/name", NAME),
    ("/mixes/cable/playback", SERIAL),
    ("/mixes/cable/playback_name", NAME),
    ("/mixes/cable/recording", SERIAL),
    ("/mixes/cable/recording_name", NAME),
    ("/mixes/channels/*/id", NAME),
    ("/mixes/channels/*/name", NAME),
    ("/mixes/channels/*/source", Count),
    ("/mixes/microphone", SERIAL),
    ("/mixes/microphone_name", NAME),
    ("/mixes/output", Word),
    // They have a section of their own.
    ("/modules", Count),
    ("/mqtt/ca_file", Path),
    ("/mqtt/discovery_prefix", NAME),
    ("/mqtt/host", Address),
    ("/mqtt/known", Count),
    ("/mqtt/name", NAME),
    ("/mqtt/node_id", SERIAL),
    ("/mqtt/password", SECRET),
    ("/mqtt/sensors/*", Id),
    ("/mqtt/username", ACCOUNT),
    ("/network_lights/*/firmware", Word),
    ("/network_lights/*/host", Address),
    ("/network_lights/*/hue/area/channels", Count),
    ("/network_lights/*/hue/area/id", SERIAL),
    ("/network_lights/*/hue/area/name", NAME),
    ("/network_lights/*/hue/bridge_id", SERIAL),
    ("/network_lights/*/hue/client_key", SECRET),
    ("/network_lights/*/hue/lights", Count),
    ("/network_lights/*/hue/trust", Word),
    ("/network_lights/*/hue/trust/pinned", SERIAL),
    ("/network_lights/*/id", Id),
    ("/network_lights/*/kind", Word),
    ("/network_lights/*/layout", Count),
    ("/network_lights/*/model", Word),
    ("/network_lights/*/name", NAME),
    ("/network_lights/*/token", SECRET),
    ("/openrgb/*/host", Address),
    ("/osd/allow", Count),
    ("/osd/block", Count),
    ("/osd/games", Count),
    ("/osd/groups", Count),
    ("/osd/hotkey", Word),
    ("/osd/layers", Count),
    ("/osd/metrics", Count),
    ("/osd/monitor", SERIAL),
    ("/osd/position", Word),
    ("/osd/show_on", Word),
    ("/osd/style/label_color", Word),
    ("/osd/style/unit_color", Word),
    ("/osd/style/value_color", Word),
    ("/pairing_code", SECRET),
    ("/profile_settings", Count),
    ("/profiles", Count),
    ("/screen_layouts", Count),
    ("/pack_key", SECRET),
    ("/pack_makers", Count),
    ("/screen_picks", Count),
    ("/screen_themes", Count),
    ("/sensor_parts/*", Id),
    ("/sensors/lhm_url", Address),
    ("/sensors/wireview_port", Word),
    ("/smbus/pawnio_module_dir", Path),
    ("/smbus/sleep_mode", Word),
    ("/smbus/trusted_ene_versions/*", Word),
    ("/thresholds", Count),
    ("/tray_temps/icon", Id),
    ("/tray_temps/sensors/*", Id),
    ("/twins", Count),
    // What couldn't be read can be anything: [`section`] names the settings only.
    ("/unreadable", Count),
    ("/updates/channel", Word),
    ("/updates/repo", NAME),
    // Older versions kept a GitHub token for updates: hidden should one turn up.
    ("/updates/token", SECRET),
    // Entries of the registry, with programs' paths.
    ("/vendor_autostart", Count),
    ("/wavelink/effects", Count),
    ("/wavelink/excluded", Count),
    ("/window_screens/*/id", Id),
    ("/window_screens/*/name", NAME),
];

/// The maps whose keys aren't the names of settings, and what of a key shows.
const KEYS: &[(&str, Show)] = &[
    ("/devices/*", Id),
    ("/devices/*/options/*", Word),
    ("/devices/*/zone_sizes/*", Word),
    ("/fans/*", Id),
    ("/fans/*/*", Id),
    ("/gpu/made/*", Id),
    ("/gpu/saved/*", Id),
    ("/graphics_cards/names/*", Id),
    ("/lcds/*", Id),
    ("/lcds/*/options/*", Word),
    // The sound devices' ids: on Linux with a serial number inside.
    ("/micfx/*", SERIAL),
    ("/micfx_outputs/*", SERIAL),
    ("/sensor_parts/*", Id),
];

/// Lines at most; no real settings come near it.
const MAX_LINES: usize = 600;

/// The rule for the text at `place`: its own, or [`Count`] of a part around it.
#[cfg(test)]
pub fn rule_for(place: &str) -> Option<Show> {
    let own = TEXTS.iter().find(|(p, _)| *p == place).map(|(_, s)| *s);
    own.or_else(|| {
        TEXTS
            .iter()
            .find(|(p, s)| *s == Count && place.strip_prefix(p).is_some_and(|rest| rest.starts_with('/')))
            .map(|(_, s)| *s)
    })
}

/// The rule for the keys of the map at `place` (which ends in `/*`).
#[cfg(test)]
pub fn key_rule_for(place: &str) -> Option<Show> {
    KEYS.iter().find(|(p, _)| *p == place).map(|(_, s)| *s).or_else(|| rule_for(place).filter(|s| *s == Count))
}

/// The settings that differ from the defaults, a line each.
pub fn section(config: &Config, masks: &mut Masks) -> String {
    let (Ok(now), Ok(default)) = (serde_json::to_value(config), serde_json::to_value(Config::default())) else {
        return "can't be read\n".to_string();
    };
    let mut lines = Vec::new();
    walk(&now, Some(&default), "", "", masks, &mut lines);
    // Which settings this version couldn't read: the first step of the place only, the
    // next can be a profile's name.
    let mut unread: Vec<&str> = config.unreadable.iter().filter_map(|u| u.path.split('/').nth(1)).collect();
    unread.sort_unstable();
    unread.dedup();
    let fields = now.as_object();
    for field in unread.into_iter().filter(|f| fields.is_some_and(|o| o.contains_key(*f)) || default.get(f).is_some()) {
        lines.push(format!("unreadable in: {field}"));
    }
    if lines.is_empty() {
        return "all at Candela's defaults\n".to_string();
    }
    let more = lines.len().saturating_sub(MAX_LINES);
    lines.truncate(MAX_LINES);
    let mut out = lines.join("\n");
    out.push('\n');
    if more > 0 {
        out.push_str(&format!("({more} more lines)\n"));
    }
    out
}

/// Hides what is somebody's own in the settings from now on, wherever it comes up:
/// what [`section`] hides, and the profiles and programs in the parts it only counts.
pub fn know(config: &Config, masks: &mut Masks) {
    section(config, masks);
    for name in config.profiles.keys() {
        masks.know(Kind::Name, name);
    }
    if let Ok(all) = serde_json::to_value(config) {
        know_named(&all, masks);
    }
}

/// Hides the programs and the names in a part of the settings, by the names of their
/// fields.
fn know_named(v: &Value, masks: &mut Masks) {
    match v {
        Value::Object(map) => {
            for (key, value) in map {
                // The programs whose sound goes somewhere are listed by their files.
                if key.to_lowercase().ends_with(".exe") {
                    know_program(key, masks);
                }
                match (key.as_str(), value) {
                    // An alert, a dashboard, a sensor, a light: whatever the user named.
                    ("name", Value::String(s)) => masks.know(Kind::Name, s),
                    ("program" | "process", Value::String(s)) => know_program(s, masks),
                    ("programs" | "allow" | "block" | "blocked", Value::Array(list)) => {
                        list.iter().filter_map(Value::as_str).for_each(|s| know_program(s, masks));
                    }
                    _ => know_named(value, masks),
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|v| know_named(v, masks)),
        _ => {}
    }
}

/// Hides a program, given as its file or its process, unless Candela knows it.
pub fn know_program(s: &str, masks: &mut Masks) {
    let stem = program_stem(s);
    if !super::known_program(&stem) {
        masks.know(Kind::Program, &stem);
    }
}

/// `C:\Games\Some Game.exe` → `some game`.
fn program_stem(s: &str) -> String {
    let name = s.rsplit(['/', '\\']).next().unwrap_or(s).trim().to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}

/// What an entry of the map at `place` has by default, for those with many settings.
fn entry_default(place: &str) -> Option<Value> {
    match place {
        "/devices" => serde_json::to_value(crate::config::DeviceSettings::default()).ok(),
        "/lcds" => serde_json::to_value(crate::config::LcdSettings::default()).ok(),
        _ => None,
    }
}

/// Adds the lines for `now`, at `place` (with `*`) shown as `called`.
fn walk(now: &Value, default: Option<&Value>, place: &str, called: &str, masks: &mut Masks, lines: &mut Vec<String>) {
    if Some(now) == default || is_empty(now) {
        return;
    }
    let rule = TEXTS.iter().find(|(p, _)| *p == place).map(|(_, s)| *s);
    if rule == Some(Count) {
        lines.push(format!("{called}: {}", count(now)));
        return;
    }
    match now {
        Value::Object(map) => {
            let keys = KEYS.iter().find(|(p, _)| p.strip_suffix("/*") == Some(place)).map(|(_, s)| *s);
            for (key, value) in map {
                match keys {
                    Some(rule) => {
                        let shown = text(key, rule, masks);
                        let called = format!("{called}[{shown}]");
                        let before = lines.len();
                        walk(value, entry_default(place).as_ref(), &format!("{place}/*"), &called, masks, lines);
                        // An entry that is all defaults is still one.
                        if lines.len() == before {
                            lines.push(format!("{called}: defaults"));
                        }
                    }
                    None => {
                        let called = if called.is_empty() { key.clone() } else { format!("{called}.{key}") };
                        walk(value, default.and_then(|d| d.get(key)), &format!("{place}/{key}"), &called, masks, lines);
                    }
                }
            }
        }
        Value::Array(list) if list.iter().any(|v| v.is_object() || v.is_array()) => {
            for (i, value) in list.iter().enumerate() {
                walk(value, None, &format!("{place}/*"), &format!("{called}[{i}]"), masks, lines);
            }
        }
        Value::Array(list) => {
            let rule = TEXTS.iter().find(|(p, _)| p.strip_suffix("/*") == Some(place)).map(|(_, s)| *s);
            let shown: Vec<String> = list.iter().map(|v| scalar(v, rule, masks)).collect();
            lines.push(format!("{called}: {}", shown.join(", ")));
        }
        _ => lines.push(format!("{called}: {}", scalar(now, rule, masks))),
    }
}

/// A switch, a number, or a text by its rule.
fn scalar(value: &Value, rule: Option<Show>, masks: &mut Masks) -> String {
    match value {
        // Without a rule: what a test should have caught.
        Value::String(s) => text(s, rule.unwrap_or(NAME), masks),
        Value::Bool(_) | Value::Null => value.to_string(),
        Value::Number(n) => match n.as_f64() {
            // 0.8 kept as 0.800000011920929.
            Some(f) if n.is_f64() => format!("{}", (f * 1000.0).round() / 1000.0),
            _ => n.to_string(),
        },
        other => count(other),
    }
}

/// A text by its rule. What is hidden is hidden in the rest of the report too.
fn text(s: &str, rule: Show, masks: &mut Masks) -> String {
    match rule {
        _ if s.trim().is_empty() => "\"\"".to_string(),
        Hidden(Kind::Secret) => {
            masks.know(Kind::Secret, s);
            "[set]".to_string()
        }
        Hidden(kind) => masks.hide(kind, s),
        Word if s.len() <= 60 && s.chars().all(|c| c.is_ascii_alphanumeric() || " #+-_.:,()&".contains(c)) => {
            masks.patterns(s)
        }
        // A serial number is found by where it is in an id.
        Id if s.len() <= 200 && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-_.:/%{}".contains(c)) => masks.patterns(s),
        Word | Id => masks.hide(Kind::Name, s),
        Address => address(s, masks),
        Path => masks.path(s),
        Program => {
            let stem = program_stem(s);
            if super::known_program(&stem) { stem } else { masks.hide(Kind::Program, &stem) }
        }
        Count => "…".to_string(),
    }
}

/// `host`, `host:port` or `http://host:port/path`: the port, and the host if it is
/// this PC.
fn address(s: &str, masks: &mut Masks) -> String {
    let (scheme, rest) = s.trim().split_once("://").map_or(("", s.trim()), |(a, b)| (a, b));
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host_port = host_port.rsplit_once('@').map_or(host_port, |(_, h)| h);
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() && (!h.contains(':') || h.starts_with('[')) => (h, Some(p)),
        _ => (host_port, None),
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let own = bare.eq_ignore_ascii_case("localhost")
        || bare.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified());
    let shown = if own { host.to_string() } else { masks.hide(Kind::Address, bare) };
    let scheme = if scheme.chars().all(|c| c.is_ascii_lowercase()) && !scheme.is_empty() { format!("{scheme}://") } else { String::new() };
    format!("{scheme}{shown}{}", port.map(|p| format!(":{p}")).unwrap_or_default())
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Object(o) => o.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::String(s) => s.is_empty(),
        _ => false,
    }
}

/// How much there is of what isn't shown.
fn count(v: &Value) -> String {
    let n = match v {
        Value::Object(o) => o.len(),
        Value::Array(a) => a.len(),
        _ => return "(set)".to_string(),
    };
    if n == 1 { "(1 entry)".to_string() } else { format!("({n} entries)") }
}
