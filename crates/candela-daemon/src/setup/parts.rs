//! The parts of the setup, and where each field of the configuration goes: into a
//! part, into a part as a secret (in the file only with "Include passwords and
//! pairing"), or nowhere because it belongs to this PC alone. See
//! `docs/design/setup-export.md`, "What a setup is".

use crate::config::Config;
use serde_json::{Map, Value};

/// A part of the setup: what the import page lists with a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    Profiles,
    Lighting,
    Devices,
    Fans,
    Sensors,
    Screens,
    Audio,
    Games,
    Gpu,
    Appearance,
    Osd,
    Connections,
    Settings,
}

impl Part {
    pub const ALL: [Part; 13] = [
        Part::Profiles,
        Part::Lighting,
        Part::Devices,
        Part::Fans,
        Part::Sensors,
        Part::Screens,
        Part::Audio,
        Part::Games,
        Part::Gpu,
        Part::Appearance,
        Part::Osd,
        Part::Connections,
        Part::Settings,
    ];

    /// Its id in the API and the file.
    pub fn id(self) -> &'static str {
        match self {
            Part::Profiles => "profiles",
            Part::Lighting => "lighting",
            Part::Devices => "devices",
            Part::Fans => "fans",
            Part::Sensors => "sensors",
            Part::Screens => "screens",
            Part::Audio => "audio",
            Part::Games => "games",
            Part::Gpu => "gpu",
            Part::Appearance => "appearance",
            Part::Osd => "osd",
            Part::Connections => "connections",
            Part::Settings => "settings",
        }
    }

    pub fn parse(id: &str) -> Option<Part> {
        Part::ALL.into_iter().find(|p| p.id() == id)
    }

    /// What the manifest calls it, for a person reading the file.
    pub fn title(self) -> &'static str {
        match self {
            Part::Profiles => "Profiles, with their fans, graphics cards and automatic switches",
            Part::Lighting => "Lighting: brightness, saved looks and palettes, thresholds, when idle",
            Part::Devices => "Devices: names, layout, calibration, driver options, components, device rules, modules",
            Part::Fans => "Fans: each channel's settings, shared curves, fan safety",
            Part::Sensors => "Sensors: sources, calculated sensors, alerts, sounds, history settings, Home's dashboards",
            Part::Screens => "Screens: LCD settings, dashboard windows, layouts, themes, pictures, screen capture",
            Part::Audio => "Audio: sources, microphone and output effects, mixes, programs, Wave Link",
            Part::Games => "Games: integrations, game lighting, game adapters",
            Part::Gpu => "Graphics cards: saved values and presets",
            Part::Appearance => "Appearance: light and dark, themes",
            Part::Osd => "On-screen display",
            Part::Connections => "Connections: OpenRGB servers, network lights, Home Assistant",
            Part::Settings => "Settings: start-up, updates, hotkeys, keyboard layouts, tray icon, developer",
        }
    }
}

/// Where a field of the configuration goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Into this part.
    In(Part),
    /// Into this part, and only in a file made with secrets.
    Secret(Part),
    /// Nowhere: it belongs to this PC (the file leaves it out, an import keeps this
    /// PC's own).
    ThisPc,
}

/// Every field of the configuration by JSON pointer, a field inside another
/// winning over it. `version` and `unreadable` are handled apart. A test checks
/// that every field of [`Config`] is here.
pub const FIELDS: &[(&str, Place)] = &[
    ("/bind", Place::ThisPc),
    ("/tailscale", Place::ThisPc),
    ("/pairing_code", Place::Secret(Part::Settings)),
    ("/fps", Place::In(Part::Lighting)),
    ("/brightness", Place::In(Part::Lighting)),
    ("/lighting_restore", Place::In(Part::Lighting)),
    ("/demo", Place::In(Part::Devices)),
    ("/hid", Place::In(Part::Devices)),
    ("/experimental_drivers", Place::In(Part::Devices)),
    ("/modules", Place::In(Part::Devices)),
    ("/tray_icon", Place::In(Part::Settings)),
    ("/startup", Place::In(Part::Settings)),
    ("/openrgb", Place::In(Part::Connections)),
    ("/network_lights", Place::In(Part::Connections)),
    ("/devices", Place::In(Part::Devices)),
    ("/lcds", Place::In(Part::Screens)),
    ("/window_screens", Place::In(Part::Screens)),
    ("/screen_themes", Place::In(Part::Screens)),
    ("/screen_layouts", Place::In(Part::Screens)),
    ("/pack_key", Place::Secret(Part::Settings)),
    ("/pack_makers", Place::In(Part::Settings)),
    ("/lcd_patched_firmware", Place::ThisPc),
    ("/screen_picks", Place::In(Part::Screens)),
    ("/active_profile", Place::In(Part::Profiles)),
    ("/profile_fade_ms", Place::In(Part::Profiles)),
    ("/profiles", Place::In(Part::Profiles)),
    ("/sensors", Place::In(Part::Sensors)),
    ("/gpu", Place::In(Part::Gpu)),
    ("/games", Place::In(Part::Games)),
    ("/games/auto_profiles", Place::In(Part::Profiles)),
    // They start programs of this PC: a file never brings any.
    ("/games/companions", Place::ThisPc),
    ("/thresholds", Place::In(Part::Lighting)),
    ("/lighting_library", Place::In(Part::Lighting)),
    ("/animation_library", Place::In(Part::Lighting)),
    ("/calculated_sensors", Place::In(Part::Sensors)),
    ("/sensor_parts", Place::In(Part::Sensors)),
    ("/graphics_cards", Place::In(Part::Sensors)),
    ("/alerts", Place::In(Part::Sensors)),
    ("/alerts_offered", Place::ThisPc),
    ("/screen", Place::In(Part::Screens)),
    ("/audio", Place::In(Part::Audio)),
    ("/wavelink", Place::In(Part::Audio)),
    ("/micfx", Place::In(Part::Audio)),
    ("/micfx_outputs", Place::In(Part::Audio)),
    ("/micfx_saved", Place::In(Part::Audio)),
    ("/mixes", Place::In(Part::Audio)),
    ("/audio_apps", Place::In(Part::Audio)),
    ("/osd", Place::In(Part::Osd)),
    ("/smbus", Place::In(Part::Devices)),
    ("/smbus/pawnio_module_dir", Place::ThisPc),
    ("/hold_in_games", Place::In(Part::Lighting)),
    ("/updates", Place::In(Part::Settings)),
    ("/updates/repo", Place::ThisPc),
    ("/developer", Place::In(Part::Settings)),
    ("/fans", Place::In(Part::Fans)),
    ("/fan_curves", Place::In(Part::Fans)),
    ("/fan_measured", Place::ThisPc),
    // The USB ports of this PC's twins.
    ("/twins", Place::ThisPc),
    ("/fan_safety", Place::In(Part::Fans)),
    ("/profile_settings", Place::In(Part::Profiles)),
    ("/idle", Place::In(Part::Lighting)),
    ("/hotkeys", Place::In(Part::Settings)),
    ("/hotkey_note", Place::In(Part::Settings)),
    ("/keyboard", Place::In(Part::Settings)),
    ("/tray_temps", Place::In(Part::Sensors)),
    ("/mqtt", Place::In(Part::Connections)),
    ("/mqtt/node_id", Place::ThisPc),
    ("/mqtt/password", Place::Secret(Part::Connections)),
    ("/history", Place::In(Part::Sensors)),
    ("/appearance", Place::In(Part::Appearance)),
    ("/dashboards", Place::In(Part::Sensors)),
    ("/gpu_board_sensors", Place::In(Part::Sensors)),
    ("/vendor_autostart", Place::ThisPc),
];

/// The secrets inside each network light (`/network_lights/<n>/…`): the Nanoleaf
/// token or Hue application key, and the Hue stream's client key.
pub const LIGHT_SECRETS: [&str; 2] = ["/token", "/hue/client_key"];

/// What each secret is, for the manifest and the page: `(pointer, words)`. The
/// network lights' and the adapters' are listed apart.
pub const SECRET_WORDS: &[(&str, &str)] = &[
    ("/pairing_code", "the pairing code other computers use"),
    ("/pack_key", "the key this PC signs its packs with"),
    ("/mqtt/password", "the Home Assistant (MQTT) password"),
];

/// The part a field belongs to (by its place in [`FIELDS`]), for a pointer at or
/// inside it; `None` for a field of this PC's or one not listed.
pub fn part_of(pointer: &str) -> Option<Part> {
    match place_of(pointer)? {
        Place::In(p) | Place::Secret(p) => Some(p),
        Place::ThisPc => None,
    }
}

/// The place of the most specific field at or above `pointer`.
pub fn place_of(pointer: &str) -> Option<Place> {
    FIELDS
        .iter()
        .filter(|(f, _)| pointer == *f || pointer.starts_with(&format!("{f}/")))
        .max_by_key(|(f, _)| f.len())
        .map(|(_, p)| *p)
}

/// The steps of a JSON pointer (`/a/b` → `a`, `b`), with `~1` and `~0` decoded.
fn steps(pointer: &str) -> Vec<String> {
    pointer
        .split('/')
        .skip(1)
        .map(|s| s.replace("~1", "/").replace("~0", "~"))
        .collect()
}

/// The value at `pointer` in `v`.
pub fn get<'a>(v: &'a Value, pointer: &str) -> Option<&'a Value> {
    v.pointer(pointer)
}

/// Sets the value at `pointer` in `v` (`None` removes it), making the objects on
/// the way when they are missing. A pointer through something that isn't an object
/// changes nothing.
pub fn set(v: &mut Value, pointer: &str, value: Option<Value>) {
    let path = steps(pointer);
    let Some((last, parents)) = path.split_last() else {
        return;
    };
    let mut node = v;
    for step in parents {
        let Value::Object(map) = node else {
            return;
        };
        if value.is_none() && !map.contains_key(step) {
            return;
        }
        node = map.entry(step.clone()).or_insert_with(|| Value::Object(Map::new()));
    }
    if let Value::Object(map) = node {
        match value {
            Some(x) => {
                map.insert(last.clone(), x);
            }
            None => {
                map.remove(last);
            }
        }
    }
}

/// The configuration with `parts` of `from` put over `onto` (both as JSON), field
/// by field as [`FIELDS`] places them: a field of those parts takes `from`'s value
/// (or its default, when `from` has none), any other keeps `onto`'s, and this PC's
/// fields always stay. Secrets come from `from` only when it carries them
/// (`from_secrets`); otherwise this PC keeps its own.
pub fn merge(onto: &Value, from: &Value, parts: &[Part], from_secrets: bool) -> Value {
    let mut out = onto.clone();
    let mut fields: Vec<&(&str, Place)> = FIELDS.iter().collect();
    // Fields before the fields inside them.
    fields.sort_by_key(|(f, _)| f.matches('/').count());
    for (field, place) in fields {
        let take = match place {
            Place::In(p) => parts.contains(p),
            Place::Secret(p) => parts.contains(p) && from_secrets,
            Place::ThisPc => false,
        };
        let value = if take { get(from, field) } else { get(onto, field) };
        set(&mut out, field, value.cloned());
    }
    if parts.contains(&Part::Connections) && !from_secrets {
        keep_light_secrets(&mut out, onto);
        // This PC's password goes only to the broker it was given for.
        // Where it goes and whom TLS trusts there.
        let broker = |v: &Value| {
            ["/mqtt/host", "/mqtt/port", "/mqtt/tls", "/mqtt/ca_file", "/mqtt/username"].map(|f| get(v, f).cloned())
        };
        if broker(&out) != broker(onto) {
            set(&mut out, "/mqtt/password", None);
        }
    }
    if parts.contains(&Part::Settings) {
        keep_taken_out(&mut out, onto);
    }
    out
}

/// What Candela took out of the user's list of keyboards for a layout is this PC's
/// business: a file's says nothing about the list here, and this PC's own stays.
fn keep_taken_out(out: &mut Value, onto: &Value) {
    let mine = keyboard_layouts(onto).cloned().unwrap_or_default();
    let Some(Value::Array(layouts)) = out.pointer_mut("/keyboard/layouts") else {
        return;
    };
    for layout in layouts {
        let same = mine.iter().find(|l| l.get("id") == layout.get("id"));
        let took_out = same.and_then(|l| l.get("took_out")).cloned();
        set(layout, "/took_out", took_out);
    }
}

fn keyboard_layouts(config: &Value) -> Option<&Vec<Value>> {
    get(config, "/keyboard/layouts").and_then(Value::as_array)
}

/// Whether the broker's password this PC has is dropped by putting `from`'s
/// Connections (without secrets) over `onto`: the file names another broker.
pub fn mqtt_password_dropped(onto: &Value, from: &Value) -> bool {
    let had = get(onto, "/mqtt/password").is_some_and(|v| !v.is_null());
    let merged = merge(onto, from, &[Part::Connections], false);
    had && get(&merged, "/mqtt/password").is_none_or(Value::is_null)
}

/// Whether an entry set aside under `unreadable` at `path` holds, is inside, or
/// would replace a field of this PC's or a secret: such an entry from a file is
/// never kept (a later version would put it back in place).
pub fn touches_protected(path: &str) -> bool {
    let protected = FIELDS.iter().filter(|(_, place)| matches!(place, Place::ThisPc | Place::Secret(_)));
    touches(path, protected.map(|(f, _)| *f)) || path.starts_with("/network_lights")
}

/// What only a backup made here brings back, not a file from elsewhere: the pairing
/// code, and what tells whose a pack is. With another's key they could sign as this PC,
/// and with their list of makers pass for somebody whose packs were added here.
pub const FROM_HERE_ONLY: [&str; 3] = ["/pairing_code", "/pack_key", "/pack_makers"];

/// Whether `path` is one of `fields`, inside one, or holds one.
pub fn touches<'a>(path: &str, mut fields: impl Iterator<Item = &'a str>) -> bool {
    let path = path.trim_end_matches('/');
    path.is_empty() || fields.any(|f| path == f || path.starts_with(&format!("{f}/")) || f.starts_with(&format!("{path}/")))
}

/// Each network light in `out` without its secrets gets this PC's (`onto`'s) for
/// the same light: the same id at the same address, so a key never goes to
/// another host.
fn keep_light_secrets(out: &mut Value, onto: &Value) {
    let Some(Value::Array(lights)) = out.get_mut("network_lights") else {
        return;
    };
    let mine = onto.get("network_lights").and_then(Value::as_array).cloned().unwrap_or_default();
    for light in lights {
        let id = light.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        // The same light at the same address, trusted the same way (a Hue
        // bridge's id and how its certificate is checked).
        let same = |l: &&Value| {
            l.get("id").and_then(Value::as_str) == Some(&id)
                && ["/kind", "/host", "/port", "/hue/bridge_id", "/hue/trust", "/hue/diyhue"]
                    .iter()
                    .all(|f| get(l, f) == get(light, f))
        };
        let Some(here) = mine.iter().find(same) else {
            continue;
        };
        for secret in LIGHT_SECRETS {
            let missing = get(light, secret).is_none_or(|v| v.is_null() || v.as_str() == Some(""));
            // The Hue key belongs to the bridge's pairing: only where the file has one.
            let has_place = secret != "/hue/client_key" || get(light, "/hue").is_some();
            if missing && has_place && let Some(v) = get(here, secret) {
                set(light, secret, Some(v.clone()));
            }
        }
    }
}

/// Takes this PC's fields out of `config` (as JSON) for a file, and the secrets too
/// unless `secrets`. Returns what each secret taken out was, for the manifest (only
/// those that had a value).
pub fn for_file(config: &mut Value, secrets: bool) -> Vec<String> {
    let mut left_out = Vec::new();
    for (field, place) in FIELDS {
        match place {
            Place::ThisPc => set(config, field, None),
            Place::Secret(_) if !secrets => {
                if get(config, field).is_some_and(|v| !v.is_null()) {
                    let words = SECRET_WORDS.iter().find(|(f, _)| f == field).map_or(*field, |(_, w)| *w);
                    left_out.push(words.to_string());
                }
                set(config, field, None);
            }
            _ => {}
        }
    }
    if let Some(Value::Array(layouts)) = config.pointer_mut("/keyboard/layouts") {
        for layout in layouts {
            set(layout, "/took_out", None);
        }
    }
    // Settings a newer version wrote, which this one keeps unread: they may hold
    // anything, a network light's key included.
    if !secrets
        && let Some(obj) = config.as_object_mut()
        && obj.remove("unreadable").is_some_and(|u| u.as_array().is_some_and(|a| !a.is_empty()))
    {
        left_out.push("the settings this version couldn't read".into());
    }
    if !secrets && let Some(Value::Array(lights)) = config.get_mut("network_lights") {
        for light in lights {
            let name = light
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.trim().is_empty())
                .or_else(|| light.get("id").and_then(Value::as_str))
                .unwrap_or("a network light")
                .to_string();
            let mut had = false;
            if light.get("token").is_some_and(|v| !v.is_null()) {
                set(light, "/token", None);
                had = true;
            }
            // The key is a field the Hue setup must have: left empty.
            if get(light, "/hue/client_key").and_then(Value::as_str).is_some_and(|k| !k.is_empty()) {
                set(light, "/hue/client_key", Some(Value::String(String::new())));
                had = true;
            }
            if had {
                left_out.push(format!("the pairing of the network light {name}"));
            }
        }
    }
    left_out
}

/// Whether a network light in a file must be paired again here: a Hue bridge or a
/// Nanoleaf without its key.
pub fn light_needs_pairing(light: &Value) -> bool {
    let kind = light.get("kind").and_then(Value::as_str).unwrap_or_default();
    let empty = |p: &str| get(light, p).is_none_or(|v| v.is_null() || v.as_str() == Some(""));
    match kind {
        "hue" => empty("/token") || (get(light, "/hue").is_some() && empty("/hue/client_key")),
        "nanoleaf" => empty("/token"),
        _ => false,
    }
}

/// The part an entry kept under `unreadable` belongs to, by its path.
pub fn part_of_unreadable(path: &str) -> Option<Part> {
    part_of(path)
}

/// Counts of what a part holds, by kind (`profile`, `curve`, …), with a few names,
/// for the page's "holds" and "replaces" lines. Settings-only parts have none.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Things(pub Vec<Thing>);

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Thing {
    pub kind: &'static str,
    pub count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
}

/// The most names a [`Thing`] lists.
const NAMES: usize = 8;

impl Things {
    fn add(&mut self, kind: &'static str, count: usize, names: impl IntoIterator<Item = String>) {
        if count > 0 {
            self.0.push(Thing { kind, count, names: names.into_iter().take(NAMES).collect() });
        }
    }
}

/// The folders of files beside the configuration, and the part each belongs to.
pub const FOLDERS: [(&str, Part); 6] = [
    ("themes", Part::Appearance),
    ("adapters", Part::Games),
    ("components", Part::Devices),
    ("devices", Part::Devices),
    ("pictures", Part::Screens),
    ("sounds", Part::Sensors),
];

/// What `part` of `cfg` holds; `files` are the folder files that go with it (their
/// names as `folder/name`).
pub fn things(part: Part, cfg: &Config, files: &[String]) -> Things {
    let mut t = Things::default();
    let in_folder = |folder: &str| -> Vec<String> {
        files
            .iter()
            .filter_map(|f| f.strip_prefix(folder)?.strip_prefix('/'))
            .filter(|n| n.ends_with(".json") && !n.starts_with('.'))
            .map(|n| n.trim_end_matches(".json").to_string())
            .collect()
    };
    match part {
        Part::Profiles => {
            t.add("profile", cfg.profiles.len(), cfg.profiles.keys().cloned());
            let rules = &cfg.games.auto_profiles;
            t.add("auto_rule", rules.len(), rules.iter().map(|r| r.profile.clone()));
        }
        Part::Lighting => {
            let lib = &cfg.lighting_library;
            t.add("look", lib.looks.len(), Vec::new());
            t.add("palette", lib.palettes.len(), Vec::new());
            let animations = &cfg.animation_library;
            t.add("animation", animations.own.len(), animations.own.iter().map(|a| a.name.clone()));
            t.add("area", animations.areas.len(), animations.areas.iter().map(|a| a.name.clone()));
            t.add("threshold", cfg.thresholds.len(), Vec::new());
        }
        Part::Devices => {
            let names = cfg.devices.iter().map(|(id, d)| d.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| id.clone()));
            t.add("device", cfg.devices.len(), names);
            let c = in_folder("components");
            t.add("component", c.len(), c);
            let r = in_folder("devices");
            t.add("device_rule", r.len(), r);
        }
        Part::Fans => {
            t.add("fan_channel", cfg.fans.values().map(|m| m.len()).sum(), Vec::new());
            t.add("curve", cfg.fan_curves.len(), cfg.fan_curves.iter().map(|c| c.name.clone()));
        }
        Part::Sensors => {
            let calc = &cfg.calculated_sensors;
            t.add("calculated_sensor", calc.len(), calc.iter().map(|c| c.name.clone()));
            t.add("alert", cfg.alerts.len(), cfg.alerts.iter().map(|a| a.name.clone()));
            t.add("sound", files.iter().filter(|f| f.starts_with("sounds/")).count(), Vec::new());
            t.add("dashboard", cfg.dashboards.len(), cfg.dashboards.iter().map(|d| d.name.clone()));
        }
        Part::Screens => {
            t.add("screen", cfg.lcds.len(), Vec::new());
            t.add("screen_window", cfg.window_screens.len(), Vec::new());
            let layouts = &cfg.screen_layouts;
            t.add("screen_layout", layouts.len(), layouts.iter().map(|l| l.name.clone()));
            t.add("screen_theme", cfg.screen_themes.len(), Vec::new());
            let pics: Vec<String> = in_folder("pictures");
            t.add("picture", pics.len(), Vec::new());
        }
        Part::Audio => {
            t.add("microphone", cfg.micfx.len(), cfg.micfx.values().map(|m| m.name.clone()));
            t.add("output", cfg.micfx_outputs.len(), cfg.micfx_outputs.values().map(|m| m.name.clone()));
            t.add("saved_preset", cfg.micfx_saved.len(), cfg.micfx_saved.iter().map(|s| s.name.clone()));
        }
        Part::Games => {
            let a = in_folder("adapters");
            t.add("adapter", a.len(), a);
        }
        Part::Gpu => {
            t.add("gpu_card", cfg.gpu.saved.len(), Vec::new());
            let presets: Vec<String> = cfg.gpu.presets.values().flatten().map(|p| p.name.clone()).collect();
            t.add("gpu_preset", presets.len(), presets);
        }
        Part::Appearance => {
            let th = in_folder("themes");
            t.add("theme", th.len(), th);
        }
        Part::Osd => {}
        Part::Connections => {
            t.add("openrgb_server", cfg.openrgb.len(), cfg.openrgb.iter().map(|s| format!("{}:{}", s.host.trim(), s.port)));
            let lights = &cfg.network_lights;
            t.add(
                "network_light",
                lights.len(),
                lights.iter().map(|l| if l.name.trim().is_empty() { l.host.clone() } else { l.name.clone() }),
            );
        }
        Part::Settings => {
            t.add("hotkey", cfg.hotkeys.len(), Vec::new());
            let layouts = &cfg.keyboard.layouts;
            t.add("keyboard_layout", layouts.len(), layouts.iter().map(|l| l.name.clone()));
        }
    }
    t
}
