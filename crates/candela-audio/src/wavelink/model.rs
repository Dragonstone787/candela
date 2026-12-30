//! What Wave Link reports, as far as Candela needs it: who answered, the input
//! devices and their inputs, the channels, the mixes, and each channel's and
//! input's effects with their switches, kept current from Wave Link's
//! notifications.
//!
//! Read tolerantly: unknown fields are ignored and entries without an id skipped.
//! The `dspEffects` of an input (the mic's own settings, such as Clipguard) are
//! never read, and an effect called `clipguard` is skipped wherever it is listed
//! (wavelink-ts's example lists it among an input's `effects`): mic settings are
//! not Candela's to switch.
//!
//! Ported from wavelink-ts (<https://github.com/Raphiiko/wavelink-ts>, commit
//! 5fef568416, MIT, see `mod.rs` for the licence): `PROTOCOL.md`
//! (`getApplicationInfo` and its notes, `getInputDevices`, `getChannels`,
//! `getMixes`, "Notifications", "Implementation Notes") and `src/types.ts`
//! (`ApplicationInfo`, `InputDevice`, `Input`, `Channel`, `Mix`, `Effect`). How
//! partial notifications are merged (a list replaced; one entry merged by its id,
//! an input device's inputs by theirs, a field replaced when the notification has
//! it) is from WaveLinkAdapter (<https://github.com/Nekit678/WaveLinkAdapter>,
//! commit 13856f7556, MIT): `src/wavelink_adapter/client.py`
//! (`_update_cached_event`, `_merge_model`, `_merge_identified_list`,
//! `_merge_input_device`), checked against WaveLink.Client
//! (<https://github.com/Agash/WaveLink.Client>, commit b58bc8d5ff, MIT):
//! `src/WaveLink.Client/WaveLinkClient.cs` (the `inputDeviceChanged` merge) and
//! `Models.cs` and `PROTOCOL.md` (`isSupported`; `effects` are software effects,
//! `dspEffects` the hardware's; the official plugin's `appID` and
//! `interfaceRevision` check).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::hash::{Hash, Hasher};

/// Effects that are mic settings, skipped wherever they are listed (lower case).
const MIC_SETTINGS: [&str; 1] = ["clipguard"];

/// The app that answered `getApplicationInfo`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AppInfo {
    /// Its name ("Elgato Wave Link").
    pub name: String,
    /// Its version ("3.1.1.3113"), when it says.
    pub version: Option<String>,
    /// Its interface revision (1 and later).
    pub interface_revision: u64,
}

/// Who answered on a port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Identity {
    /// Wave Link 3.
    WaveLink(AppInfo),
    /// Some other program (or nothing that speaks JSON-RPC).
    Other,
    /// Wave Link, but not a version Candela knows: why, for the card.
    Incompatible(String),
}

/// Tells Wave Link from other programs by `getApplicationInfo`'s answer: the app
/// id `EWL` and an interface revision of 1 or later, as the official plugin checks;
/// a version, when given, must be 3.x.
pub(crate) fn identify(result: &Value) -> Identity {
    let Some(app) = result.as_object() else {
        return Identity::Other;
    };
    if app.get("appID").and_then(Value::as_str) != Some("EWL") {
        return Identity::Other;
    }
    let name = text(app.get("name")).unwrap_or("Elgato Wave Link").to_owned();
    let version = text(app.get("version")).map(str::to_owned);
    let shown = match &version {
        Some(v) => format!("Wave Link {v}"),
        None => "This Wave Link".to_owned(),
    };
    if let Some(v) = &version {
        let major = v.split('.').next().and_then(|m| m.trim().parse::<u64>().ok());
        if major != Some(3) {
            return Identity::Incompatible(format!("{shown} isn't supported: Candela knows Wave Link 3's interface."));
        }
    }
    match app.get("interfaceRevision").and_then(Value::as_u64) {
        Some(revision) if revision >= 1 => Identity::WaveLink(AppInfo { name, version, interface_revision: revision }),
        _ => Identity::Incompatible(format!("{shown} doesn't report the interface Candela knows (revision 1 or later).")),
    }
}

/// An effect and its switch.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub struct Effect {
    pub id: String,
    pub name: String,
    /// Wave Link's switch (`isEnabled`).
    pub on: bool,
    /// False when Wave Link says the effect can't run (`isSupported: false`).
    pub supported: bool,
}

impl Effect {
    /// One entry of an `effects` list. Fields it lacks come from `old`, the entry
    /// with its id before (a notification may carry only what changed).
    fn parse(value: &Value, old: Option<&Effect>) -> Option<Effect> {
        let id = text(value.get("id"))?.to_owned();
        let on = value.get("isEnabled").and_then(Value::as_bool).or(old.map(|o| o.on))?;
        let name = text(value.get("name")).map(str::to_owned).or_else(|| old.map(|o| o.name.clone())).unwrap_or_else(|| id.clone());
        let supported = value.get("isSupported").and_then(Value::as_bool).or(old.map(|o| o.supported)).unwrap_or(true);
        Some(Effect { id, name, on, supported })
    }
}

/// An `effects` list, replacing `old` (entries keep the fields the list leaves out).
fn effects(value: Option<&Value>, old: &[Effect]) -> Vec<Effect> {
    let Some(list) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out: Vec<Effect> = Vec::new();
    for entry in list {
        let id = text(entry.get("id")).unwrap_or_default();
        if MIC_SETTINGS.contains(&id.to_lowercase().as_str()) || out.iter().any(|e| e.id == id) {
            continue;
        }
        if let Some(effect) = Effect::parse(entry, old.iter().find(|e| e.id == id)) {
            out.push(effect);
        }
    }
    out
}

/// An input of an input device (a mic's capsule, an XLR socket).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub struct Input {
    pub id: String,
    pub name: String,
    /// Its effects (`effects`; never `dspEffects`).
    pub effects: Vec<Effect>,
}

impl Input {
    fn parse(value: &Value) -> Option<Input> {
        let id = text(value.get("id"))?.to_owned();
        let name = text(value.get("name")).unwrap_or(&id).to_owned();
        Some(Input { effects: effects(value.get("effects"), &[]), id, name })
    }

    /// Merges a partial update of this input.
    fn merge(&mut self, update: &Value) {
        if let Some(name) = text(update.get("name")) {
            name.clone_into(&mut self.name);
        }
        if update.get("effects").is_some_and(Value::is_array) {
            self.effects = effects(update.get("effects"), &self.effects);
        }
    }
}

/// An input device: an Elgato Wave mic or interface, or any other mic Wave Link uses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub struct InputDevice {
    pub id: String,
    pub name: String,
    /// Elgato Wave hardware (`deviceType` `commonWave` or `waveXLRPro`, or the
    /// older `isWaveDevice`), not a third-party device.
    pub wave: bool,
    pub inputs: Vec<Input>,
}

impl InputDevice {
    fn parse(value: &Value) -> Option<InputDevice> {
        let id = text(value.get("id"))?.to_owned();
        let name = text(value.get("name")).unwrap_or(&id).to_owned();
        Some(InputDevice { id, name, wave: is_wave(value).unwrap_or(false), inputs: list(value.get("inputs"), Input::parse) })
    }

    /// Merges a partial update (`inputDeviceChanged`): its inputs by their ids.
    fn merge(&mut self, update: &Value) {
        if let Some(name) = text(update.get("name")) {
            name.clone_into(&mut self.name);
        }
        if let Some(wave) = is_wave(update) {
            self.wave = wave;
        }
        for entry in update.get("inputs").and_then(Value::as_array).into_iter().flatten() {
            let Some(id) = text(entry.get("id")) else { continue };
            match self.inputs.iter_mut().find(|i| i.id == id) {
                Some(input) => input.merge(entry),
                None => self.inputs.extend(Input::parse(entry)),
            }
        }
    }
}

fn is_wave(value: &Value) -> Option<bool> {
    match text(value.get("deviceType")) {
        Some(kind) => Some(kind == "commonWave" || kind == "waveXLRPro"),
        None => value.get("isWaveDevice").and_then(Value::as_bool),
    }
}

/// A channel of Wave Link's mixer (a mic, an app, a game).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub effects: Vec<Effect>,
}

impl Channel {
    fn parse(value: &Value) -> Option<Channel> {
        let id = text(value.get("id"))?.to_owned();
        let name = text(value.get("name")).unwrap_or(&id).to_owned();
        Some(Channel { effects: effects(value.get("effects"), &[]), id, name })
    }

    /// Merges a partial update (`channelChanged`).
    fn merge(&mut self, update: &Value) {
        if let Some(name) = text(update.get("name")) {
            name.clone_into(&mut self.name);
        }
        if update.get("effects").is_some_and(Value::is_array) {
            self.effects = effects(update.get("effects"), &self.effects);
        }
    }
}

/// A mix (Stream Mix, Monitor Mix).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub struct Mix {
    pub id: String,
    pub name: String,
}

impl Mix {
    fn parse(value: &Value) -> Option<Mix> {
        let id = text(value.get("id"))?.to_owned();
        let name = text(value.get("name")).unwrap_or(&id).to_owned();
        Some(Mix { id, name })
    }
}

/// Who an effect belongs to: a channel or an input, by ids. In JSON:
/// `{"channel": "…"}` or `{"device": "…", "input": "…"}`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "OwnerFields", into = "OwnerFields")]
pub enum Owner {
    /// A channel, by its id.
    Channel(String),
    /// An input, by its device's id and its own.
    Input { device: String, input: String },
}

impl Owner {
    pub fn channel(channel: &str) -> Owner {
        Owner::Channel(channel.to_owned())
    }

    pub fn input(device: &str, input: &str) -> Owner {
        Owner::Input { device: device.to_owned(), input: input.to_owned() }
    }

    /// From the ids JSON gives: a channel's alone, or a device's and an input's.
    fn from_ids(channel: Option<String>, device: Option<String>, input: Option<String>) -> Option<Owner> {
        let given = |s: Option<String>| s.filter(|s| !s.is_empty());
        match (given(channel), given(device), given(input)) {
            (Some(channel), None, None) => Some(Owner::Channel(channel)),
            (None, Some(device), Some(input)) => Some(Owner::Input { device, input }),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct OwnerFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    input: Option<String>,
}

impl TryFrom<OwnerFields> for Owner {
    type Error = String;

    fn try_from(o: OwnerFields) -> Result<Owner, String> {
        Owner::from_ids(o.channel, o.device, o.input).ok_or_else(|| "a channel's id, or a device's and an input's".into())
    }
}

impl From<Owner> for OwnerFields {
    fn from(owner: Owner) -> OwnerFields {
        match owner {
            Owner::Channel(channel) => OwnerFields { channel: Some(channel), ..OwnerFields::default() },
            Owner::Input { device, input } => OwnerFields { device: Some(device), input: Some(input), ..OwnerFields::default() },
        }
    }
}

/// One effect, by ids only (never names or positions, so a renamed channel or
/// effects in a new order still find the same effect). In JSON:
/// `{"channel": "…", "effect": "…"}` or `{"device": "…", "input": "…", "effect": "…"}`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "KeyFields", into = "KeyFields")]
pub struct EffectKey {
    pub owner: Owner,
    pub effect: String,
}

impl EffectKey {
    pub fn channel(channel: &str, effect: &str) -> EffectKey {
        EffectKey { owner: Owner::Channel(channel.to_owned()), effect: effect.to_owned() }
    }

    pub fn input(device: &str, input: &str, effect: &str) -> EffectKey {
        EffectKey { owner: Owner::Input { device: device.to_owned(), input: input.to_owned() }, effect: effect.to_owned() }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct KeyFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    input: Option<String>,
    effect: String,
}

impl TryFrom<KeyFields> for EffectKey {
    type Error = String;

    fn try_from(k: KeyFields) -> Result<EffectKey, String> {
        if k.effect.is_empty() {
            return Err("the effect's id is empty".into());
        }
        let Some(owner) = Owner::from_ids(k.channel, k.device, k.input) else {
            return Err("an effect belongs to a channel, or to a device's input".into());
        };
        Ok(EffectKey { owner, effect: k.effect })
    }
}

impl From<EffectKey> for KeyFields {
    fn from(key: EffectKey) -> KeyFields {
        let OwnerFields { channel, device, input } = key.owner.into();
        KeyFields { channel, device, input, effect: key.effect }
    }
}

/// Everything Candela follows of Wave Link.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub struct Snapshot {
    pub devices: Vec<InputDevice>,
    pub channels: Vec<Channel>,
    pub mixes: Vec<Mix>,
}

impl Snapshot {
    /// The input devices from `getInputDevices` (or `inputDevicesChanged`):
    /// `{"inputDevices": [...]}`. False when the answer isn't shaped so.
    pub(crate) fn set_devices(&mut self, result: &Value) -> bool {
        let Some(found) = result.get("inputDevices").filter(|v| v.is_array()) else {
            return false;
        };
        self.devices = list(Some(found), InputDevice::parse);
        true
    }

    /// The channels from `getChannels` (or `channelsChanged`): `{"channels": [...]}`.
    pub(crate) fn set_channels(&mut self, result: &Value) -> bool {
        let Some(found) = result.get("channels").filter(|v| v.is_array()) else {
            return false;
        };
        self.channels = list(Some(found), Channel::parse);
        true
    }

    /// The mixes from `getMixes` (or `mixesChanged`): `{"mixes": [...]}`.
    pub(crate) fn set_mixes(&mut self, result: &Value) -> bool {
        let Some(found) = result.get("mixes").filter(|v| v.is_array()) else {
            return false;
        };
        self.mixes = list(Some(found), Mix::parse);
        true
    }

    /// Follows one notification: a whole list replaces the one known, a single
    /// entry is merged by its id (or added). Others (outputs, level meters, the
    /// focused app) are ignored.
    pub(crate) fn apply(&mut self, method: &str, params: &Value) {
        match method {
            "inputDevicesChanged" => {
                self.set_devices(params);
            }
            "channelsChanged" => {
                self.set_channels(params);
            }
            "mixesChanged" => {
                self.set_mixes(params);
            }
            "inputDeviceChanged" => merge(&mut self.devices, params, InputDevice::parse, InputDevice::merge),
            "channelChanged" => merge(&mut self.channels, params, Channel::parse, Channel::merge),
            "mixChanged" => merge(&mut self.mixes, params, Mix::parse, |mix, update| {
                if let Some(name) = text(update.get("name")) {
                    name.clone_into(&mut mix.name);
                }
            }),
            _ => {}
        }
    }

    /// The effect a key names, if listed.
    pub fn effect(&self, key: &EffectKey) -> Option<&Effect> {
        let effects = match &key.owner {
            Owner::Channel(channel) => &self.channels.iter().find(|c| c.id == *channel)?.effects,
            Owner::Input { device, input } => {
                &self.devices.iter().find(|d| d.id == *device)?.inputs.iter().find(|i| i.id == *input)?.effects
            }
        };
        effects.iter().find(|e| e.id == key.effect)
    }

    /// Every effect listed, the channels' first, with its key.
    pub fn effects(&self) -> Vec<(EffectKey, &Effect)> {
        let mut all = Vec::new();
        for channel in &self.channels {
            for effect in &channel.effects {
                all.push((EffectKey::channel(&channel.id, &effect.id), effect));
            }
        }
        for device in &self.devices {
            for input in &device.inputs {
                for effect in &input.effects {
                    all.push((EffectKey::input(&device.id, &input.id, &effect.id), effect));
                }
            }
        }
        all
    }

    /// A fingerprint of everything listed: it changes when the lists do.
    pub(crate) fn shape(&self) -> u64 {
        let mut hasher = std::hash::DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }
}

/// The entries of a JSON list that parse.
fn list<T>(value: Option<&Value>, parse: impl Fn(&Value) -> Option<T>) -> Vec<T> {
    value.and_then(Value::as_array).map(|l| l.iter().filter_map(parse).collect()).unwrap_or_default()
}

/// Merges a partial update into the entry with its id, or adds it.
fn merge<T>(list: &mut Vec<T>, update: &Value, parse: impl Fn(&Value) -> Option<T>, merge: impl Fn(&mut T, &Value))
where
    T: HasId,
{
    let Some(id) = text(update.get("id")) else { return };
    match list.iter_mut().find(|e| e.id() == id) {
        Some(entry) => merge(entry, update),
        None => list.extend(parse(update)),
    }
}

trait HasId {
    fn id(&self) -> &str;
}

impl HasId for InputDevice {
    fn id(&self) -> &str {
        &self.id
    }
}

impl HasId for Channel {
    fn id(&self) -> &str {
        &self.id
    }
}

impl HasId for Mix {
    fn id(&self) -> &str {
        &self.id
    }
}

/// A non-empty string.
fn text(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wave_link_3_is_told_from_other_programs_and_versions() {
        let info = json!({"appID": "EWL", "operatingSystem": "windows", "name": "Elgato Wave Link", "version": "3.1.1.3113", "build": 3113, "interfaceRevision": 1, "somethingNew": [1]});
        assert_eq!(
            identify(&info),
            Identity::WaveLink(AppInfo { name: "Elgato Wave Link".into(), version: Some("3.1.1.3113".into()), interface_revision: 1 })
        );
        // Later 3.x with a later revision; and a 3.0 that gives no version.
        assert!(matches!(identify(&json!({"appID": "EWL", "version": "3.2.5.3731", "interfaceRevision": 2})), Identity::WaveLink(_)));
        assert!(matches!(identify(&json!({"appID": "EWL", "name": "Elgato Wave Link", "interfaceRevision": 1})), Identity::WaveLink(_)));
        // Another program.
        assert_eq!(identify(&json!({"appID": "SOMETHING", "interfaceRevision": 1})), Identity::Other);
        assert_eq!(identify(&json!([1, 2])), Identity::Other);
        assert_eq!(identify(&Value::Null), Identity::Other);
        // Wave Link, but not one Candela knows.
        let Identity::Incompatible(why) = identify(&json!({"appID": "EWL", "version": "4.0.0.100", "interfaceRevision": 3})) else {
            panic!("version 4 accepted");
        };
        assert!(why.contains("4.0.0.100"), "{why}");
        assert!(matches!(identify(&json!({"appID": "EWL", "version": "3.1.1", "interfaceRevision": 0})), Identity::Incompatible(_)));
        assert!(matches!(identify(&json!({"appID": "EWL", "version": "3.1.1"})), Identity::Incompatible(_)));
        assert!(matches!(identify(&json!({"appID": "EWL", "version": "beta", "interfaceRevision": 1})), Identity::Incompatible(_)));
    }

    fn devices() -> Value {
        json!({"inputDevices": [
            {"id": "wave3", "name": "Wave:3", "deviceType": "commonWave", "inputs": [
                {"id": "in1", "name": "Wave:3", "isMuted": false, "gain": {"value": 0.5}, "micPcMix": {"value": 0.5},
                 "effects": [{"id": "clipguard", "name": "Clipguard", "isEnabled": true}, {"id": "nr", "name": "Noise removal", "isEnabled": true}],
                 "dspEffects": [{"id": "lowcut", "name": "Low Cut", "isEnabled": true}]}
            ]},
            {"name": "no id"},
            {"id": "usbmic", "name": "USB mic", "deviceType": "thirdParty", "inputs": [{"id": "in1", "name": "USB mic"}, {"name": "no id"}]}
        ]})
    }

    fn channels() -> Value {
        json!({"channels": [
            {"id": "mic", "name": "Microphone", "type": "Hardware", "isMuted": false, "level": 0.75, "mixes": [{"id": "stream_mix", "level": 0.8, "isMuted": false}],
             "effects": [{"id": "vf", "name": "Voice Focus", "isEnabled": true, "isSupported": true}, {"id": "eq", "name": "EQ", "isEnabled": false}, {"id": "nvidia", "name": "Noise removal", "isEnabled": true, "isSupported": false}, {"name": "no id", "isEnabled": true}, {"id": "nostate", "name": "no switch"}]},
            {"id": "music", "name": "Music", "type": "Software", "apps": [{"id": "com.spotify.music", "name": "Spotify"}], "effects": []}
        ]})
    }

    #[test]
    fn lists_are_read_tolerantly_without_mic_settings() {
        let mut s = Snapshot::default();
        assert!(s.set_devices(&devices()));
        assert!(s.set_channels(&channels()));
        assert!(s.set_mixes(&json!({"mixes": [{"id": "stream_mix", "name": "Stream Mix", "level": 1.0}, {"id": "monitor_mix", "name": "Monitor Mix"}]})));
        assert_eq!(s.devices.len(), 2);
        assert!(s.devices[0].wave);
        assert!(!s.devices[1].wave);
        // Clipguard and the dspEffects are left out, as is anything without an id.
        assert_eq!(s.devices[0].inputs[0].effects, vec![Effect { id: "nr".into(), name: "Noise removal".into(), on: true, supported: true }]);
        assert_eq!(s.devices[1].inputs.len(), 1);
        let ids: Vec<&str> = s.channels[0].effects.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["vf", "eq", "nvidia"]);
        assert!(!s.channels[0].effects[2].supported);
        assert_eq!(s.mixes.len(), 2);
        assert_eq!(s.effect(&EffectKey::channel("mic", "eq")).map(|e| e.on), Some(false));
        assert_eq!(s.effect(&EffectKey::input("wave3", "in1", "nr")).map(|e| e.on), Some(true));
        assert_eq!(s.effect(&EffectKey::input("wave3", "in1", "clipguard")), None);
        assert_eq!(s.effects().len(), 4);
        // An answer of another shape is refused, and the lists stay.
        assert!(!s.set_channels(&json!({"items": []})));
        assert!(!s.set_devices(&json!([])));
        assert_eq!(s.channels.len(), 2);
    }

    #[test]
    fn notifications_replace_lists_and_merge_entries_by_id() {
        let mut s = Snapshot::default();
        s.set_devices(&devices());
        s.set_channels(&channels());
        let before = s.shape();
        // A level or a mute changes nothing Candela follows.
        s.apply("channelChanged", &json!({"id": "mic", "level": 0.2, "isMuted": true}));
        s.apply("levelMeterChanged", &json!({"channels": [{"id": "mic", "levelLeftPercentage": 50}]}));
        assert_eq!(s.shape(), before);
        // A channel's effects: the list replaced, fields it leaves out kept.
        s.apply("channelChanged", &json!({"id": "mic", "effects": [{"id": "eq", "isEnabled": true}, {"id": "vf", "isEnabled": true}]}));
        let mic = &s.channels[0];
        assert_eq!(mic.effects.len(), 2);
        assert_eq!(mic.effects[0], Effect { id: "eq".into(), name: "EQ".into(), on: true, supported: true });
        assert_ne!(s.shape(), before);
        // A renamed channel keeps its effects.
        s.apply("channelChanged", &json!({"id": "mic", "name": "Mic (Wave:3)"}));
        assert_eq!(s.channels[0].name, "Mic (Wave:3)");
        assert_eq!(s.channels[0].effects.len(), 2);
        // An input device's inputs merged by their ids, a new one added.
        s.apply("inputDeviceChanged", &json!({"id": "wave3", "inputs": [{"id": "in1", "isMuted": true, "effects": [{"id": "nr", "isEnabled": false}]}, {"id": "in2", "name": "Second", "effects": [{"id": "fx", "name": "Fx", "isEnabled": true}]}]}));
        let wave = &s.devices[0];
        assert_eq!(wave.inputs.len(), 2);
        assert_eq!(wave.inputs[0].effects, vec![Effect { id: "nr".into(), name: "Noise removal".into(), on: false, supported: true }]);
        assert_eq!(wave.inputs[1].effects[0].name, "Fx");
        // A new channel, then the whole list again.
        s.apply("channelChanged", &json!({"id": "game", "name": "Game", "effects": []}));
        assert_eq!(s.channels.len(), 3);
        s.apply("channelsChanged", &channels());
        assert_eq!(s.channels.len(), 2);
        s.apply("inputDevicesChanged", &json!({"inputDevices": []}));
        assert!(s.devices.is_empty());
        s.apply("mixesChanged", &json!({"mixes": [{"id": "stream_mix", "name": "Stream"}]}));
        s.apply("mixChanged", &json!({"id": "stream_mix", "name": "Stream Mix", "level": 0.4}));
        assert_eq!(s.mixes, vec![Mix { id: "stream_mix".into(), name: "Stream Mix".into() }]);
    }

    #[test]
    fn effect_keys_are_ids_in_flat_json() {
        let key = EffectKey::channel("mic", "vf");
        assert_eq!(serde_json::to_value(&key).unwrap(), json!({"channel": "mic", "effect": "vf"}));
        let key = EffectKey::input("wave3", "in1", "nr");
        let v = serde_json::to_value(&key).unwrap();
        assert_eq!(v, json!({"device": "wave3", "input": "in1", "effect": "nr"}));
        assert_eq!(serde_json::from_value::<EffectKey>(v).unwrap(), key);
        for bad in [
            json!({"effect": "vf"}),
            json!({"channel": "mic", "device": "wave3", "input": "in1", "effect": "vf"}),
            json!({"device": "wave3", "effect": "vf"}),
            json!({"channel": "mic", "effect": ""}),
            json!({"channel": "", "effect": "vf"}),
        ] {
            assert!(serde_json::from_value::<EffectKey>(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn owners_are_ids_in_flat_json() {
        assert_eq!(serde_json::to_value(Owner::channel("mic")).unwrap(), json!({"channel": "mic"}));
        let input = Owner::input("wave3", "in1");
        let v = serde_json::to_value(&input).unwrap();
        assert_eq!(v, json!({"device": "wave3", "input": "in1"}));
        assert_eq!(serde_json::from_value::<Owner>(v).unwrap(), input);
        assert_eq!(EffectKey::input("wave3", "in1", "nr").owner, input);
        for bad in [json!({}), json!({"channel": ""}), json!({"device": "wave3"}), json!({"channel": "mic", "input": "in1"}), json!("mic")] {
            assert!(serde_json::from_value::<Owner>(bad.clone()).is_err(), "{bad}");
        }
    }
}
