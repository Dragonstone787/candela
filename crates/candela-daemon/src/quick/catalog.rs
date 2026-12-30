//! What quick control can do, to choose from: for the Hotkeys tab, `candela do --list` and
//! other programs. The names here are English, for the log and the command line; the
//! website has its own words for each [`Action::id`].

use super::{Action, Mix};
use crate::config::Config;
use crate::fans::cooling;
use candela_gpu::presets::{DEFAULT_ID, DEFAULT_NAME};
use serde_json::{Value, json};

/// An action to choose.
pub struct Entry {
    /// [`Action::id`].
    pub id: &'static str,
    /// What it belongs to, for a page's headings.
    pub group: &'static str,
    pub name: &'static str,
    /// The fields that go with it, in the order `candela do` takes them.
    pub needs: &'static [&'static str],
}

const fn entry(group: &'static str, id: &'static str, name: &'static str, needs: &'static [&'static str]) -> Entry {
    Entry { id, group, name, needs }
}

/// Every action, in the order a page lists them.
pub const ENTRIES: &[Entry] = &[
    entry("lighting", "lighting_toggle", "Lighting on/off", &[]),
    entry("lighting", "lighting_on", "Lighting on", &[]),
    entry("lighting", "lighting_off", "Lighting off", &[]),
    entry("lighting", "brightness_up", "Brightness up", &[]),
    entry("lighting", "brightness_down", "Brightness down", &[]),
    entry("lighting", "brightness", "Brightness", &["value"]),
    entry("lighting", "look", "Look", &["name"]),
    entry("profiles", "profile", "Profile", &["name"]),
    entry("profiles", "profile_next", "Next profile", &[]),
    entry("profiles", "profile_previous", "Previous profile", &[]),
    entry("cooling", "cooling", "Cooling", &["preset"]),
    entry("cooling", "cooling_cycle", "Next cooling profile", &[]),
    entry("graphics", "gpu_preset", "GPU preset", &["card", "preset"]),
    entry("graphics", "gpu_stock", "GPU to stock", &[]),
    entry("sound", "volume", "Volume", &["value"]),
    entry("sound", "mute", "Sound", &["on"]),
    entry("sound", "volume_up", "Volume up", &[]),
    entry("sound", "volume_down", "Volume down", &[]),
    entry("sound", "volume_mute", "Sound on/off", &[]),
    entry("sound", "media_play_pause", "Play/Pause", &[]),
    entry("sound", "media_next", "Next track", &[]),
    entry("sound", "media_previous", "Previous track", &[]),
    entry("sound", "microphone_toggle", "Microphone on/off", &[]),
    entry("sound", "microphone_talk", "Hold to talk", &[]),
    entry("sound", "mixer_mute", "Mute", &["channel", "mix"]),
    entry("sound", "wavelink_rearm", "Wave Link: re-arm effects", &[]),
    entry("pc", "monitor_brightness_up", "Monitors brighter", &[]),
    entry("pc", "monitor_brightness_down", "Monitors darker", &[]),
    entry("pc", "monitor_brightness", "Monitor brightness", &["value"]),
    entry("pc", "display_toggle", "On-screen display on/off", &[]),
    entry("pc", "cancel_shutdown", "Cancel a shutdown", &[]),
    entry("keys", "key_press", "Press a key", &["keys"]),
];

/// The actions that only a key somebody presses can do.
const KEY_ONLY: [&str; 2] = ["microphone_talk", "key_press"];

fn entry_of(action: &Action) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.id == action.id())
}

/// Whether there is anything to do it with here: the system can (`monitors`: set their
/// brightness), its module is installed.
fn offered(cfg: &Config, monitors: bool, id: &str) -> bool {
    match id {
        "microphone_toggle" | "microphone_talk" => candela_audio::microphones_supported(),
        "volume" | "mute" | "volume_up" | "volume_down" | "volume_mute" => candela_audio::volume_supported(),
        "media_play_pause" | "media_next" | "media_previous" => candela_audio::media_supported(),
        "mixer_mute" => crate::mixes::enabled(cfg),
        "wavelink_rearm" => crate::wavelink::enabled(cfg),
        "display_toggle" => candela_osd::SUPPORTED,
        "key_press" => crate::hotkeys::SUPPORTED,
        "monitor_brightness_up" | "monitor_brightness_down" | "monitor_brightness" => monitors,
        _ => true,
    }
}

/// The PC's sound, muted or not.
fn sound(muted: bool) -> &'static str {
    if muted { "Off" } else { "On" }
}

/// What can be chosen for an action now; `None` where there is nothing to choose.
fn choices(cfg: &Config, id: &str) -> Option<Vec<Value>> {
    let named = |name: &String| json!({ "set": { "name": name }, "label": name });
    Some(match id {
        "profile" => cfg.profiles.keys().map(named).collect(),
        "look" => cfg.lighting_library.looks.iter().map(|l| named(&l.name)).collect(),
        "cooling" => cooling::ALL.iter().map(|p| json!({ "set": { "preset": p }, "label": cooling::name(p) })).collect(),
        "gpu_preset" => {
            let mut out = Vec::new();
            for (card, list) in cfg.gpu.presets.iter().filter(|(_, list)| !list.is_empty()) {
                // The card's name, as it was when a preset was made.
                let detail = list.iter().rev().find_map(|p| p.made.as_ref()).map_or(card, |m| &m.card);
                let own = list.iter().map(|p| (p.id.as_str(), p.name.as_str()));
                for (preset, name) in own.chain([(DEFAULT_ID, DEFAULT_NAME)]) {
                    out.push(json!({ "set": { "card": card, "preset": preset }, "label": name, "detail": detail }));
                }
            }
            out
        }
        "mute" => [true, false].iter().map(|on| json!({ "set": { "on": on }, "label": sound(*on) })).collect(),
        "mixer_mute" => {
            let mut out = Vec::new();
            for c in &cfg.mixes.channels {
                let mixes = if c.source.has_monitor() { &[Mix::Both, Mix::Stream, Mix::Monitor][..] } else { &[Mix::Both] };
                out.extend(mixes.iter().map(|mix| json!({ "set": { "channel": c.id, "mix": mix }, "label": c.name })));
            }
            out
        }
        _ => return None,
    })
}

/// Every action there is something to do with, as JSON: `id`, `group`, `name`, `repeats`
/// (holding its key goes on), `key_only`, `needs` (the fields that go with it, in the
/// order `candela do` takes them), and what there is for them: `choices` (each with the
/// fields to `set`, its `label` and, for a graphics card's, the card as `detail`) or
/// `number` (a field from `min` to `max`). `monitors`: their brightness can be set here.
pub fn view(cfg: &Config, monitors: bool) -> Vec<Value> {
    let repeats = [
        Action::BrightnessUp,
        Action::BrightnessDown,
        Action::VolumeUp,
        Action::VolumeDown,
        Action::MonitorBrightnessUp,
        Action::MonitorBrightnessDown,
    ]
    .map(|a| a.id());
    let of = |e: &Entry| {
        let mut v = json!({
            "id": e.id,
            "group": e.group,
            "name": e.name,
            "repeats": repeats.contains(&e.id),
            "key_only": KEY_ONLY.contains(&e.id),
            "needs": e.needs,
        });
        if let Some(list) = choices(cfg, e.id) {
            v["choices"] = json!(list);
        }
        if e.needs == ["value"] {
            v["number"] = json!({ "field": "value", "min": 0, "max": 1, "step": 0.05 });
        }
        v
    };
    ENTRIES.iter().filter(|e| offered(cfg, monitors, e.id)).map(of).collect()
}

/// What goes with an action by its name: the profile, the look, the channel, how bright.
/// `None` for an action that needs nothing.
pub fn what(cfg: &Config, action: &Action) -> Option<String> {
    Some(match action {
        Action::Brightness { value } | Action::Volume { value } | Action::MonitorBrightness { value } => format!("{} %", (value * 100.0).round()),
        Action::Mute { on } => sound(*on).into(),
        Action::Profile { name } | Action::Look { name } => name.clone(),
        Action::KeyPress { keys } => keys.clone(),
        Action::Cooling { preset } => cooling::name(preset).to_string(),
        Action::GpuPreset { card, preset } => {
            let own = cfg.gpu.presets.get(card).and_then(|l| l.iter().find(|p| p.id == *preset));
            own.map_or(if preset == DEFAULT_ID { DEFAULT_NAME } else { preset }, |p| &p.name).to_string()
        }
        Action::MixerMute { channel, .. } => {
            cfg.mixes.channels.iter().find(|c| c.id == *channel).map_or(channel, |c| &c.name).clone()
        }
        _ => return None,
    })
}

/// An action in words: "Profile: Gaming".
pub fn describe(cfg: &Config, action: &Action) -> String {
    let name = entry_of(action).map_or(action.id(), |e| e.name);
    match (action, what(cfg, action)) {
        (Action::Brightness { .. } | Action::Volume { .. } | Action::MonitorBrightness { .. }, Some(share)) => format!("{name} {share}"),
        (_, Some(what)) => format!("{name}: {what}"),
        (_, None) => name.to_string(),
    }
}

/// That the settings don't have what an action is for ([`Action::possible`]).
pub fn gone(cfg: &Config, action: &Action) -> String {
    match action {
        Action::WavelinkRearm => crate::wavelink::NOT_INSTALLED.into(),
        _ => format!("{}: Candela has nothing by that name now", describe(cfg, action)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One of each, with something that goes with it.
    pub fn every() -> Vec<Action> {
        let text = || "x".to_string();
        vec![
            Action::LightingToggle,
            Action::LightingOn,
            Action::LightingOff,
            Action::BrightnessUp,
            Action::BrightnessDown,
            Action::Brightness { value: 0.5 },
            Action::Look { name: text() },
            Action::Profile { name: text() },
            Action::ProfileNext,
            Action::ProfilePrevious,
            Action::Cooling { preset: "quiet".into() },
            Action::CoolingCycle,
            Action::GpuPreset { card: text(), preset: text() },
            Action::GpuStock,
            Action::Volume { value: 0.5 },
            Action::Mute { on: true },
            Action::VolumeUp,
            Action::VolumeDown,
            Action::VolumeMute,
            Action::MediaPlayPause,
            Action::MediaNext,
            Action::MediaPrevious,
            Action::MicrophoneToggle,
            Action::MicrophoneTalk,
            Action::MixerMute { channel: text(), mix: Mix::Stream },
            Action::WavelinkRearm,
            Action::MonitorBrightnessUp,
            Action::MonitorBrightnessDown,
            Action::MonitorBrightness { value: 0.5 },
            Action::DisplayToggle,
            Action::CancelShutdown,
            Action::KeyPress { keys: "Ctrl+C".into() },
        ]
    }

    #[test]
    fn the_catalogue_has_every_action_with_the_fields_it_reads() {
        let ids: Vec<&str> = every().iter().map(Action::id).collect();
        assert_eq!(ids, ENTRIES.iter().map(|e| e.id).collect::<Vec<_>>());
        for (action, entry) in every().iter().zip(ENTRIES) {
            let mut v = serde_json::to_value(action).unwrap();
            let fields = v.as_object_mut().unwrap();
            assert_eq!(fields.remove("action"), Some(json!(entry.id)));
            let mut needs: Vec<&str> = entry.needs.to_vec();
            needs.sort_unstable();
            assert_eq!(fields.keys().map(String::as_str).collect::<Vec<_>>(), needs, "{}", entry.id);
        }
        // What the page is told of holding a key is what holding it does.
        let told = view(&Config::default(), true);
        assert!(told.iter().any(|v| v["id"] == "monitor_brightness" && v["number"]["field"] == "value"));
        assert!(!view(&Config::default(), false).iter().any(|v| v["id"].as_str().unwrap().starts_with("monitor_")));
        for action in every() {
            let on_page = told.iter().find(|v| v["id"] == action.id());
            assert!(on_page.is_none_or(|v| v["repeats"] == action.repeats()), "{}", action.id());
        }
    }

    #[test]
    fn choices_are_what_the_settings_have() {
        let cfg: Config = serde_json::from_value(json!({
            "profiles": { "Default": {}, "Gaming": {} },
            "lighting_library": { "looks": [{ "name": "Evening", "scene": {} }] },
            "gpu": { "presets": { "nvml:GPU-1": [
                { "id": "quiet", "name": "Quiet", "values": {}, "made": { "card": "RTX 5090" } }
            ] } },
            "modules": ["micfx"],
            "mixes": { "channels": [
                { "id": "spotify", "name": "Spotify", "source": { "kind": "app", "exe": "spotify.exe" } },
                { "id": "line", "name": "Line in", "source": { "kind": "input", "id": "{x}" } }
            ] },
        }))
        .unwrap();
        let list = view(&cfg, true);
        let of = |id: &str| list.iter().find(|a| a["id"] == id).unwrap_or(&Value::Null)["choices"].clone();
        let labels = |id: &str| of(id).as_array().unwrap().iter().map(|c| c["label"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(labels("profile"), ["Default", "Gaming"]);
        assert_eq!(labels("look"), ["Evening"]);
        assert_eq!(labels("cooling"), ["Quiet", "Balanced", "Performance", "Custom"]);
        assert_eq!(labels("gpu_preset"), ["Quiet", "Default"]);
        assert_eq!(of("gpu_preset")[0], json!({ "set": { "card": "nvml:GPU-1", "preset": "quiet" }, "label": "Quiet", "detail": "RTX 5090" }));
        // A program is heard in the headphones too; a line input only goes to the stream.
        assert_eq!(labels("mixer_mute"), ["Spotify", "Spotify", "Spotify", "Line in"]);
        assert!(of("lighting_toggle").is_null());
        // Each choice reads as its action, and the settings have what it is for.
        for a in list.iter().filter(|a| a["choices"].is_array()) {
            for c in a["choices"].as_array().unwrap() {
                let mut asked = c["set"].clone();
                asked["action"] = a["id"].clone();
                let action: Action = serde_json::from_value(asked).unwrap();
                assert!(action.possible(&cfg), "{action:?}");
            }
        }
        assert!(!list.iter().any(|a| a["id"] == "wavelink_rearm"), "its module isn't installed");
        assert!(!Action::Profile { name: "gone".into() }.possible(&cfg));
        assert!(!Action::MixerMute { channel: "line".into(), mix: Mix::Monitor }.possible(&cfg));
        assert_eq!(describe(&cfg, &Action::GpuPreset { card: "nvml:GPU-1".into(), preset: "quiet".into() }), "GPU preset: Quiet");
        assert_eq!(describe(&cfg, &Action::Brightness { value: 0.3 }), "Brightness 30 %");
        assert_eq!(describe(&cfg, &Action::Volume { value: 0.3 }), "Volume 30 %");
        assert_eq!(describe(&cfg, &Action::MonitorBrightness { value: 0.3 }), "Monitor brightness 30 %");
        assert_eq!(describe(&cfg, &Action::Mute { on: true }), "Sound: Off");
        assert_eq!(describe(&cfg, &Action::GpuStock), "GPU to stock");
        assert_eq!(what(&cfg, &Action::GpuPreset { card: "nvml:GPU-1".into(), preset: "quiet".into() }).as_deref(), Some("Quiet"));
        assert_eq!(what(&cfg, &Action::GpuStock), None);
    }
}
