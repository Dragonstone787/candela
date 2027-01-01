//! What Home Assistant sees, through its MQTT discovery: one device for this PC
//! with a light (on/off and brightness), a select for the profile, one for the
//! cooling profile, and the chosen sensors; their availability comes from the
//! link's last will. The topics, the discovery messages, the states, the commands
//! and when each is published.
//!
//! Topics: `candela/<node>/status` (`online`/`offline`, kept by the broker),
//! `candela/<node>/<lighting|profile|cooling>` and `.../set`, and
//! `candela/<node>/sensor/<id>`. Discovery: `<prefix>/<light|select|sensor>/
//! <node>/<id>/config`, not kept by the broker but sent again whenever Home
//! Assistant says it is back (`<prefix>/status`), as its documentation suggests,
//! so entities never outlive their settings as ghosts.

use super::{Control, KnownSensor, MqttConfig};
use crate::fans::cooling;
use crate::quick::{self, Action, Shown};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

/// The topics of one PC.
pub struct Topics {
    prefix: String,
    node: String,
    base: String,
}

impl Topics {
    pub fn new(prefix: &str, node: &str) -> Self {
        Self {
            prefix: prefix.trim_end_matches('/').to_string(),
            node: node.to_string(),
            base: format!("candela/{node}"),
        }
    }

    /// `online` or `offline`, kept by the broker; the last will says `offline`.
    pub fn availability(&self) -> String {
        format!("{}/status", self.base)
    }

    /// Home Assistant's own status: `online` when it (re)starts.
    pub fn birth(&self) -> String {
        format!("{}/status", self.prefix)
    }

    pub fn state(&self, object: &str) -> String {
        format!("{}/{object}", self.base)
    }

    pub fn command(&self, object: &str) -> String {
        format!("{}/{object}/set", self.base)
    }

    fn sensor(&self, object: &str) -> String {
        format!("{}/sensor/{object}", self.base)
    }

    fn config(&self, component: &str, object: &str) -> String {
        format!("{}/{component}/{}/{object}/config", self.prefix, self.node)
    }
}

/// What the link reads each round.
pub struct World {
    pub brightness: f32,
    pub profile: String,
    pub profiles: Vec<String>,
    /// A cooling preset's id, `"custom"`, or `None` when Candela runs no fan.
    pub cooling: Option<String>,
    pub sensors: Vec<Shown>,
}

impl World {
    pub fn read(state: &crate::state::AppState, cfg: &MqttConfig) -> Self {
        let (brightness, profiles) = {
            let c = crate::state::lock(&state.config);
            (c.brightness, c.profiles.keys().cloned().collect())
        };
        Self {
            brightness,
            profile: state.active_profile(),
            profiles,
            cooling: if cfg.control.cooling { cooling::current(state) } else { None },
            sensors: Self::sensors(state, cfg),
        }
    }

    /// The sensors to announce, with the name and unit they last had while their
    /// source is away; those that never had a value wait. What is new is kept in the
    /// settings.
    fn sensors(state: &crate::state::AppState, cfg: &MqttConfig) -> Vec<Shown> {
        let now: Vec<Shown> = cfg.sensors.iter().map(|n| quick::shown(state, n)).collect();
        let mut known = crate::state::lock(&state.config).mqtt.known.clone();
        let (shown, changed) = with_known(now, &mut known);
        if changed {
            crate::state::lock(&state.config).mqtt.known = known;
            state.save_config();
        }
        shown
    }
}

/// `now` with what `known` keeps: a sensor with a value is learnt (true when that
/// changed something), one without takes its last name and unit, and one never seen
/// with a value is left out until it has one.
fn with_known(now: Vec<Shown>, known: &mut BTreeMap<String, KnownSensor>) -> (Vec<Shown>, bool) {
    let mut changed = false;
    let mut out = Vec::new();
    for mut s in now {
        if s.value.is_some() {
            let k = KnownSensor { label: s.label.clone(), part: s.part.clone(), unit: s.unit.clone() };
            if known.get(&s.name) != Some(&k) {
                known.insert(s.name.clone(), k);
                changed = true;
            }
        } else {
            let Some(k) = known.get(&s.name) else { continue };
            s.label.clone_from(&k.label);
            s.part.clone_from(&k.part);
            s.unit.clone_from(&k.unit);
        }
        out.push(s);
    }
    (out, changed)
}

/// One message: `(topic, payload)`.
pub type Message = (String, String);

/// An entity: its discovery message and its state now.
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    /// `(topic, payload)` of its discovery message.
    pub config: Message,
    pub state: Message,
    /// A sensor (sent at most once per interval) rather than a control (sent at
    /// once when it changes).
    pub sensor: bool,
    /// Its name, for Settings.
    pub name: String,
}

/// The id of a signal in topics and Home Assistant's ids (`cpu.temp` →
/// `cpu_temp`): letters, digits, `_` and `-` only.
pub fn object_id(signal: &str) -> String {
    let id: String = signal
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c.to_ascii_lowercase() } else { '_' })
        .collect();
    let id = id.trim_matches('_').to_string();
    if id.is_empty() { "value".into() } else { id }
}

/// A sensor's name in Home Assistant (which puts the PC's name before it).
fn sensor_name(s: &Shown) -> String {
    let name = match s.name.as_str() {
        "cpu.temp" => "CPU temperature",
        "gpu.temp" => "GPU temperature",
        "gpu.hotspot" => "GPU hot spot temperature",
        "gpu.vram_temp" => "GPU memory temperature",
        quick::COOLANT | "aio.coolant_temp" => "Coolant temperature",
        "cpu.load" => "CPU load",
        "gpu.load" => "GPU load",
        "mem.load" => "Memory load",
        "disk.temp" => "Hottest drive temperature",
        "disk.read" => "Drives read",
        "disk.write" => "Drives write",
        "net.down" => "Network download",
        "net.up" => "Network upload",
        "cpu.power" => "CPU power",
        "gpu.power" => "GPU power",
        // Two drives are both "Composite Temperature": the part's name first.
        _ => {
            return match s.part.as_deref().filter(|p| !s.label.starts_with(p)) {
                Some(part) => format!("{part} {}", s.label),
                None => s.label.clone(),
            };
        }
    };
    name.into()
}

/// Home Assistant's device class and the decimals for a unit.
fn unit_kind(unit: &str) -> (Option<&'static str>, u8) {
    match unit {
        "°C" | "°F" => (Some("temperature"), 1),
        "W" => (Some("power"), 0),
        "V" => (Some("voltage"), 2),
        "A" => (Some("current"), 1),
        "MHz" | "GHz" | "Hz" => (Some("frequency"), 0),
        "GB" | "MB" => (Some("data_size"), 1),
        "MB/s" | "Mbit/s" => (Some("data_rate"), 1),
        "%" | "RPM" | "rpm" => (None, 0),
        _ => (None, 1),
    }
}

/// The light's state: `{"state", "brightness" (percent), "color_mode"}`.
pub fn light_state(brightness: f32) -> String {
    let pct = (brightness.clamp(0.0, 1.0) * 100.0).round() as u32;
    if pct == 0 {
        json!({ "state": "OFF", "color_mode": "brightness" }).to_string()
    } else {
        json!({ "state": "ON", "brightness": pct, "color_mode": "brightness" }).to_string()
    }
}

/// A select's state: the option, or `None` (Home Assistant shows "unknown").
fn select_state(option: Option<&str>) -> String {
    option.unwrap_or("None").to_string()
}

/// A sensor's state: the number with its decimals, or `None` without a value.
pub fn sensor_state(value: Option<f64>, decimals: u8) -> String {
    match value {
        Some(v) => {
            let text = format!("{v:.prec$}", prec = usize::from(decimals));
            // No "-0.0".
            if text.trim_start_matches('-').chars().all(|c| c == '0' || c == '.') {
                text.trim_start_matches('-').to_string()
            } else {
                text
            }
        }
        None => "None".into(),
    }
}

/// The PC as Home Assistant's device, and where the messages come from.
pub struct Ha {
    pub topics: Topics,
    node: String,
    device: Value,
    origin: Value,
}

impl Ha {
    pub fn new(cfg: &MqttConfig, node: &str, name: &str) -> Self {
        let version = env!("CARGO_PKG_VERSION");
        Self {
            topics: Topics::new(&cfg.discovery_prefix, node),
            node: node.to_string(),
            device: json!({
                "identifiers": [format!("candela_{node}")],
                "name": name,
                "manufacturer": "Candela",
                "model": "Candela",
                "sw_version": version,
            }),
            origin: json!({
                "name": "Candela",
                "sw_version": version,
                "support_url": format!("https://github.com/{}", crate::update::DEFAULT_REPO),
            }),
        }
    }

    fn config(&self, component: &str, object: &str, name: &str, mut fields: Value) -> Message {
        fields["name"] = json!(name);
        fields["unique_id"] = json!(format!("candela_{}_{object}", self.node));
        fields["availability_topic"] = json!(self.topics.availability());
        fields["device"] = self.device.clone();
        fields["origin"] = self.origin.clone();
        (self.topics.config(component, object), fields.to_string())
    }

    /// Every entity the settings expose, with its state in `world`.
    pub fn entities(&self, control: &Control, world: &World) -> Vec<Entity> {
        let t = &self.topics;
        let mut out = Vec::new();
        if control.lighting {
            out.push(Entity {
                config: self.config(
                    "light",
                    "lighting",
                    "Lighting",
                    json!({
                        "schema": "json",
                        "state_topic": t.state("lighting"),
                        "command_topic": t.command("lighting"),
                        "brightness": true,
                        "brightness_scale": 100,
                        "supported_color_modes": ["brightness"],
                        "icon": "mdi:led-strip-variant",
                    }),
                ),
                state: (t.state("lighting"), light_state(world.brightness)),
                sensor: false,
                name: "Lighting".into(),
            });
            out.push(Entity {
                config: self.config(
                    "select",
                    "profile",
                    "Profile",
                    json!({
                        "state_topic": t.state("profile"),
                        "command_topic": t.command("profile"),
                        "options": world.profiles,
                        "icon": "mdi:palette",
                    }),
                ),
                state: (t.state("profile"), select_state(Some(&world.profile).filter(|p| world.profiles.contains(p)).map(String::as_str))),
                sensor: false,
                name: "Profile".into(),
            });
        }
        if control.cooling {
            let options: Vec<&str> = cooling::ALL.iter().map(|id| cooling::name(id)).collect();
            let now = world.cooling.as_deref().filter(|c| cooling::ALL.contains(c)).map(cooling::name);
            out.push(Entity {
                config: self.config(
                    "select",
                    "cooling",
                    "Cooling profile",
                    json!({
                        "state_topic": t.state("cooling"),
                        "command_topic": t.command("cooling"),
                        "options": options,
                        "icon": "mdi:fan",
                    }),
                ),
                state: (t.state("cooling"), select_state(now)),
                sensor: false,
                name: "Cooling profile".into(),
            });
        }
        let mut seen = Vec::new();
        for s in &world.sensors {
            let object = object_id(&s.name);
            if seen.contains(&object) {
                continue;
            }
            seen.push(object.clone());
            let (class, decimals) = unit_kind(&s.unit);
            let decimals = if s.name == quick::COOLANT { 1 } else { decimals };
            let mut fields = json!({
                "state_topic": t.sensor(&object),
                "state_class": "measurement",
                "suggested_display_precision": decimals,
            });
            if !s.unit.is_empty() {
                fields["unit_of_measurement"] = json!(s.unit);
            }
            if let Some(c) = class {
                fields["device_class"] = json!(c);
            }
            let name = sensor_name(s);
            out.push(Entity {
                config: self.config("sensor", &object, &name, fields),
                state: (t.sensor(&object), sensor_state(s.value, decimals)),
                sensor: true,
                name,
            });
        }
        out
    }

    /// The topics to subscribe to: Home Assistant's status, and the commands the
    /// settings allow.
    pub fn subscriptions(&self, control: &Control) -> Vec<String> {
        let mut out = vec![self.topics.birth()];
        if control.lighting {
            out.push(self.topics.command("lighting"));
            out.push(self.topics.command("profile"));
        }
        if control.cooling {
            out.push(self.topics.command("cooling"));
        }
        out
    }

    /// What a message on a command topic asks for; `None` for other topics.
    /// A command the settings don't allow is refused, even though the link doesn't
    /// listen for it then.
    pub fn command(&self, control: &Control, topic: &str, payload: &[u8]) -> Option<Result<Action, String>> {
        let t = &self.topics;
        let text = String::from_utf8_lossy(payload).trim().to_string();
        let refused = |what: &str| Err(format!("Home Assistant may not change {what} (Settings → Connections)"));
        if topic == t.command("lighting") {
            return Some(if control.lighting { light_command(&text) } else { refused("the lighting") });
        }
        if topic == t.command("profile") {
            return Some(if control.lighting {
                Ok(Action::Profile { name: text })
            } else {
                refused("the profile")
            });
        }
        if topic == t.command("cooling") {
            return Some(if !control.cooling {
                refused("the cooling profile")
            } else {
                cooling::ALL
                    .iter()
                    .find(|id| id.eq_ignore_ascii_case(&text) || cooling::name(id).eq_ignore_ascii_case(&text))
                    .map(|id| Action::Cooling { preset: (*id).to_string() })
                    .ok_or_else(|| format!("{text:?} is not a cooling profile"))
            });
        }
        None
    }
}

/// The light's command (JSON schema): `{"state": "ON", "brightness": 40}`, or
/// plain `ON`/`OFF`.
fn light_command(text: &str) -> Result<Action, String> {
    let (on, brightness) = match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(m)) => (
            m.get("state").and_then(Value::as_str).map(str::to_ascii_uppercase),
            m.get("brightness").and_then(Value::as_f64),
        ),
        _ => (Some(text.to_ascii_uppercase()), None),
    };
    match (on.as_deref(), brightness) {
        (Some("OFF"), _) => Ok(Action::LightingOff),
        (_, Some(b)) if b.is_finite() => {
            let value = (b / 100.0).clamp(0.0, 1.0) as f32;
            Ok(if value <= 0.0 { Action::LightingOff } else { Action::Brightness { value } })
        }
        (Some("ON"), _) => Ok(Action::LightingOn),
        _ => Err(format!("{text:?} is not a light command")),
    }
}

/// Controls' changes go out at most this often.
const CONTROL_MIN: Duration = Duration::from_millis(500);
/// After discovery messages, states wait this long, so Home Assistant has
/// subscribed to them first (states aren't kept by the broker).
pub const STATES_AFTER_CONFIG: Duration = Duration::from_millis(1500);

/// What has been published, to send only what changed: discovery messages when
/// they change (and empty ones for entities that went), controls' states at once,
/// sensors' at most once per interval.
#[derive(Default)]
pub struct Outbox {
    configs: BTreeMap<String, String>,
    /// State topic → payload and when it went out.
    states: HashMap<String, (String, Instant)>,
    /// States wait until then after discovery messages went out.
    states_from: Option<Instant>,
}

impl Outbox {
    /// A new connection that knows the discovery messages sent before it (by a
    /// connection with other settings), so the entities no longer wanted are
    /// removed from Home Assistant, not left behind.
    pub fn after(topics: impl IntoIterator<Item = String>) -> Self {
        Self {
            configs: topics.into_iter().map(|t| (t, String::new())).collect(),
            ..Self::default()
        }
    }

    /// Everything again: Home Assistant (re)started.
    pub fn reset(&mut self) {
        for payload in self.configs.values_mut() {
            payload.clear();
        }
        self.states.clear();
        self.states_from = None;
    }

    /// The discovery topics Home Assistant may know of.
    pub fn topics(&self) -> Vec<String> {
        self.configs.keys().cloned().collect()
    }

    /// The messages to publish now for `entities`.
    pub fn round(&mut self, entities: &[Entity], interval: Duration, now: Instant) -> Vec<Message> {
        let mut out = Vec::new();
        let wanted: BTreeMap<&String, &String> = entities.iter().map(|e| (&e.config.0, &e.config.1)).collect();
        // Entities that went: an empty discovery message removes them.
        let gone: Vec<String> = self.configs.keys().filter(|k| !wanted.contains_key(k)).cloned().collect();
        for topic in gone {
            self.configs.remove(&topic);
            out.push((topic, String::new()));
        }
        for (topic, payload) in wanted {
            if self.configs.get(topic) != Some(payload) {
                self.configs.insert(topic.clone(), payload.clone());
                out.push((topic.clone(), payload.clone()));
                // Its state again, once Home Assistant listens.
                self.states_from = Some(now + STATES_AFTER_CONFIG);
                self.states.retain(|_, _| false);
            }
        }
        if self.states_from.is_some_and(|t| now < t) {
            return out;
        }
        for e in entities {
            let (topic, payload) = &e.state;
            let due = match self.states.get(topic) {
                None => true,
                Some((last, _)) if last == payload => false,
                Some((_, at)) => now.duration_since(*at) >= if e.sensor { interval } else { CONTROL_MIN },
            };
            if due {
                self.states.insert(topic.clone(), (payload.clone(), now));
                out.push((topic.clone(), payload.clone()));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> MqttConfig {
        MqttConfig::default()
    }

    fn shown(name: &str, value: Option<f64>, unit: &str) -> Shown {
        Shown {
            name: name.into(),
            signal: Some(name.into()),
            label: name.into(),
            part: None,
            value,
            unit: unit.into(),
            text: String::new(),
        }
    }

    fn world() -> World {
        World {
            brightness: 0.8,
            profile: "Gaming".into(),
            profiles: vec!["Default".into(), "Gaming".into()],
            cooling: Some("balanced".into()),
            sensors: vec![shown("cpu.temp", Some(54.26), "°C"), shown("gpu.load", None, "%")],
        }
    }

    #[test]
    fn two_drives_are_told_apart_by_their_part() {
        let drive = |part: &str| Shown {
            label: "Composite Temperature".into(),
            part: Some(part.into()),
            ..shown("sensor:nvme0/temp1", Some(41.0), "°C")
        };
        assert_eq!(sensor_name(&drive("Samsung 990 PRO")), "Samsung 990 PRO Composite Temperature");
        assert_eq!(sensor_name(&drive("WD Black SN850X")), "WD Black SN850X Composite Temperature");
        // Not twice, and the known signals keep their own names.
        let named = Shown { label: "Samsung 990 PRO Composite".into(), ..drive("Samsung 990 PRO") };
        assert_eq!(sensor_name(&named), "Samsung 990 PRO Composite");
        assert_eq!(sensor_name(&Shown { part: Some("Ryzen".into()), ..shown("cpu.temp", Some(50.0), "°C") }), "CPU temperature");
    }

    #[test]
    fn a_sensor_away_keeps_its_name_and_unit_and_a_new_one_waits_for_a_value() {
        let drive = |value| Shown {
            label: "Composite Temperature".into(),
            part: Some("Samsung 990 PRO".into()),
            ..shown("sensor:nvme0/temp1", value, "°C")
        };
        let mut known = BTreeMap::new();
        // Never had a value: not announced yet.
        let (out, changed) = with_known(vec![shown("sensor:new", None, "")], &mut known);
        assert!(out.is_empty() && !changed);
        // Learnt once, kept the same afterwards.
        let (out, changed) = with_known(vec![drive(Some(41.0))], &mut known);
        assert!(changed && out.len() == 1);
        assert!(!with_known(vec![drive(Some(42.0))], &mut known).1);
        // Its source is away: its last name and unit.
        let away = Shown { label: "sensor:nvme0/temp1".into(), part: None, unit: String::new(), ..drive(None) };
        let (out, changed) = with_known(vec![away], &mut known);
        assert!(!changed);
        assert_eq!((out[0].unit.as_str(), sensor_name(&out[0]).as_str()), ("°C", "Samsung 990 PRO Composite Temperature"));
        assert_eq!(out[0].value, None);
    }

    #[test]
    fn the_entities_the_settings_allow() {
        let ha = Ha::new(&cfg(), "gaming_pc", "Gaming PC");
        let all = ha.entities(&Control { lighting: true, cooling: true }, &world());
        let names: Vec<&str> = all.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Lighting", "Profile", "Cooling profile", "CPU temperature", "GPU load"]);
        let light: Value = serde_json::from_str(&all[0].config.1).unwrap();
        assert_eq!(all[0].config.0, "homeassistant/light/gaming_pc/lighting/config");
        assert_eq!(light["schema"], "json");
        assert_eq!(light["command_topic"], "candela/gaming_pc/lighting/set");
        assert_eq!(light["unique_id"], "candela_gaming_pc_lighting");
        assert_eq!(light["availability_topic"], "candela/gaming_pc/status");
        assert_eq!(light["device"]["identifiers"], json!(["candela_gaming_pc"]));
        assert_eq!(light["device"]["name"], "Gaming PC");
        assert_eq!(light["origin"]["name"], "Candela");
        let state: Value = serde_json::from_str(&all[0].state.1).unwrap();
        assert_eq!(state, json!({"state": "ON", "brightness": 80, "color_mode": "brightness"}));
        let select: Value = serde_json::from_str(&all[1].config.1).unwrap();
        assert_eq!(select["options"], json!(["Default", "Gaming"]));
        let cooling: Value = serde_json::from_str(&all[2].config.1).unwrap();
        assert_eq!(cooling["options"], json!(["Quiet", "Balanced", "Performance", "Custom"]));
        assert_eq!(all[1].state, ("candela/gaming_pc/profile".into(), "Gaming".into()));
        assert_eq!(all[2].state.1, "Balanced");
        let cpu: Value = serde_json::from_str(&all[3].config.1).unwrap();
        assert_eq!((cpu["device_class"].as_str(), cpu["unit_of_measurement"].as_str()), (Some("temperature"), Some("°C")));
        assert_eq!(all[3].state, ("candela/gaming_pc/sensor/cpu_temp".into(), "54.3".into()));
        // No value: "None", which Home Assistant shows as unknown.
        assert_eq!(all[4].state.1, "None");
        // Sensors only.
        let sensors_only = ha.entities(&Control { lighting: false, cooling: false }, &world());
        assert!(sensors_only.iter().all(|e| e.sensor));
        assert_eq!(ha.subscriptions(&Control { lighting: false, cooling: false }), ["homeassistant/status"]);
        assert_eq!(
            ha.subscriptions(&Control { lighting: true, cooling: true }),
            ["homeassistant/status", "candela/gaming_pc/lighting/set", "candela/gaming_pc/profile/set", "candela/gaming_pc/cooling/set"]
        );
    }

    #[test]
    fn commands_follow_the_permissions() {
        let ha = Ha::new(&cfg(), "pc", "PC");
        let both = Control { lighting: true, cooling: true };
        let cmd = |c: &Control, t: &str, p: &str| ha.command(c, t, p.as_bytes());
        assert_eq!(cmd(&both, "candela/pc/lighting/set", r#"{"state":"OFF"}"#), Some(Ok(Action::LightingOff)));
        assert_eq!(cmd(&both, "candela/pc/lighting/set", r#"{"state":"ON"}"#), Some(Ok(Action::LightingOn)));
        assert_eq!(
            cmd(&both, "candela/pc/lighting/set", r#"{"state":"ON","brightness":40}"#),
            Some(Ok(Action::Brightness { value: 0.4 }))
        );
        assert_eq!(cmd(&both, "candela/pc/lighting/set", r#"{"brightness":0}"#), Some(Ok(Action::LightingOff)));
        assert_eq!(cmd(&both, "candela/pc/lighting/set", "off"), Some(Ok(Action::LightingOff)));
        assert!(cmd(&both, "candela/pc/lighting/set", "dance").unwrap().is_err());
        assert_eq!(cmd(&both, "candela/pc/profile/set", "Gaming"), Some(Ok(Action::Profile { name: "Gaming".into() })));
        assert_eq!(cmd(&both, "candela/pc/cooling/set", "Quiet"), Some(Ok(Action::Cooling { preset: "quiet".into() })));
        assert_eq!(cmd(&both, "candela/pc/cooling/set", "Custom"), Some(Ok(Action::Cooling { preset: "custom".into() })));
        assert!(cmd(&both, "candela/pc/cooling/set", "Turbo").unwrap().is_err());
        assert_eq!(cmd(&both, "candela/pc/status", "online"), None);
        // Sensors only: every command is refused.
        let none = Control { lighting: false, cooling: false };
        for t in ["candela/pc/lighting/set", "candela/pc/profile/set", "candela/pc/cooling/set"] {
            let e = cmd(&none, t, "ON").unwrap().unwrap_err();
            assert!(e.contains("may not change"), "{e}");
        }
    }

    #[test]
    fn states_go_out_when_they_change_controls_at_once_sensors_by_interval() {
        let ha = Ha::new(&cfg(), "pc", "PC");
        let control = Control { lighting: true, cooling: false };
        let mut w = world();
        let mut out = Outbox::default();
        let t0 = Instant::now();
        let interval = Duration::from_secs(10);
        // Discovery first; the states once Home Assistant listens.
        let first = out.round(&ha.entities(&control, &w), interval, t0);
        assert_eq!(first.len(), 4);
        assert!(first.iter().all(|(t, _)| t.ends_with("/config")));
        assert!(out.round(&ha.entities(&control, &w), interval, t0 + Duration::from_secs(1)).is_empty());
        let states = out.round(&ha.entities(&control, &w), interval, t0 + STATES_AFTER_CONFIG);
        assert_eq!(states.len(), 4);
        // Nothing changed: nothing goes out.
        let t1 = t0 + Duration::from_secs(3);
        assert!(out.round(&ha.entities(&control, &w), interval, t1).is_empty());
        // The lighting goes off: at once. A sensor changes: not before its interval.
        w.brightness = 0.0;
        w.sensors[0].value = Some(60.0);
        let sent = out.round(&ha.entities(&control, &w), interval, t1);
        assert_eq!(sent, [("candela/pc/lighting".to_string(), light_state(0.0))]);
        let later = out.round(&ha.entities(&control, &w), interval, t0 + STATES_AFTER_CONFIG + interval);
        assert_eq!(later, [("candela/pc/sensor/cpu_temp".to_string(), "60.0".to_string())]);
        // A sensor dropped from the settings: removed from Home Assistant.
        w.sensors.truncate(1);
        let removed = out.round(&ha.entities(&control, &w), interval, t0 + Duration::from_secs(30));
        assert_eq!(removed, [("homeassistant/sensor/pc/gpu_load/config".to_string(), String::new())]);
        // A new profile changes the select's options: its discovery message again.
        w.profiles.push("Work".into());
        let again = out.round(&ha.entities(&control, &w), interval, t0 + Duration::from_secs(31));
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].0, "homeassistant/select/pc/profile/config");
        // Home Assistant restarted: every discovery message again, nothing removed.
        out.reset();
        let all = out.round(&ha.entities(&control, &w), interval, t0 + Duration::from_secs(40));
        assert_eq!(all.len(), 3);
        assert!(all.iter().all(|(t, p)| t.ends_with("/config") && !p.is_empty()));
    }

    #[test]
    fn a_new_connection_removes_what_the_last_one_showed_and_is_now_off() {
        let ha = Ha::new(&cfg(), "pc", "PC");
        let mut before = Outbox::default();
        let w = world();
        let t0 = Instant::now();
        before.round(&ha.entities(&Control { lighting: true, cooling: false }, &w), Duration::from_secs(10), t0);
        // Settings: sensors only. The new connection removes the light and the select.
        let mut out = Outbox::after(before.topics());
        let sent = out.round(&ha.entities(&Control { lighting: false, cooling: false }, &w), Duration::from_secs(10), t0);
        let removed: Vec<&str> = sent.iter().filter(|(_, p)| p.is_empty()).map(|(t, _)| t.as_str()).collect();
        assert_eq!(removed, ["homeassistant/light/pc/lighting/config", "homeassistant/select/pc/profile/config"]);
        assert_eq!(sent.len(), 4, "the two sensors' discovery messages too: {sent:?}");
        assert_eq!(out.topics().len(), 2);
    }

    #[test]
    fn ids_and_values_for_home_assistant() {
        assert_eq!(object_id("cpu.temp"), "cpu_temp");
        assert_eq!(object_id("sensor:hwmon/k10temp/Tctl"), "sensor_hwmon_k10temp_tctl");
        assert_eq!(object_id("..."), "value");
        assert_eq!(sensor_state(Some(-0.01), 1), "0.0");
        assert_eq!(sensor_state(Some(41.0), 0), "41");
        assert_eq!(sensor_state(None, 1), "None");
        let off: Value = serde_json::from_str(&light_state(0.004)).unwrap();
        assert_eq!(off, json!({"state": "OFF", "color_mode": "brightness"}));
    }
}
