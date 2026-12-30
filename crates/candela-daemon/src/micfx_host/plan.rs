//! Putting Candela's audio plugin on a microphone or an output and taking it off
//! again (docs/protocols/windows-capture-apo.md and windows-render-apo.md: their
//! sections 2.4 and 2.5, 4.4, 4.7, 4.8, 7.2 to 7.8, 10.3, 11 and 13), as plain
//! rules over a [`Machine`]: the registry under `HKLM`, the plugin's folder,
//! Windows Audio and the check that the engine runs the plugin. The real machine
//! is `win.rs`; the tests run every job on one in memory, byte for byte against
//! the descriptions' golden values.
//!
//! Every change goes through [`Guarded`], which refuses anything outside what the
//! descriptions allow (their section 11):
//!
//! - the six effect values of the chosen endpoint's `FxProperties` key (an
//!   [`Endpoint`] is a microphone or an output, nothing else), and there only
//!   changes that keep every other object in its slot and in its order, put
//!   Candela where it belongs (first in an output's endpoint list, last in every
//!   other list) and touch a slot's mode list only while nothing but Candela is in
//!   the slot ([`Policy::slot_change`]);
//! - Candela's own keys, its four class keys and engine-list entries;
//! - the protected-mode value only for the one button, and to put back what that
//!   button found once no microphone and no output has Candela any more (one
//!   record for both, render section 3.4).
//!
//! Permissions are two grants per kind of device and nothing else ([`Grant`]);
//! the only service is Windows Audio ([`Machine::restart_audio`]).

use super::ids::{BACKUP_KEY, COPYRIGHT, Flow, MAJOR_VERSION, MINOR_VERSION, OWN_KEY, RENDER_OWN_KEY, Slot};

pub const REG_SZ: u32 = 1;
pub const REG_EXPAND_SZ: u32 = 2;
pub const REG_BINARY: u32 = 3;
pub const REG_DWORD: u32 = 4;
pub const REG_MULTI_SZ: u32 = 7;
pub const REG_QWORD: u32 = 11;

/// The microphones (capture section 4.3).
pub const CAPTURE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Capture";
/// The outputs (render section 4.3).
pub const RENDER: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render";
/// Where the protected-mode value lives (section 3.4).
pub const AUDIO_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Audio";
pub const PROTECTED: &str = "DisableProtectedAudioDG";
pub const CLASSES: &str = r"SOFTWARE\Classes\CLSID";
pub const APO_LIST: &str = r"SOFTWARE\Classes\AudioEngine\AudioProcessingObjects";
/// The key above Candela's own, deleted with them when nothing else is in it.
pub const CANDELA_KEY: &str = r"SOFTWARE\Candela";
const FX: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}";
const MODES: &str = "{d3993a3f-99c2-4402-b5ec-a92a0367664b}";
/// The default processing mode, as section 13.2 writes it.
pub const DEFAULT_MODE: &str = "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}";
/// Equalizer APO's classes: its pre-mix class (microphones, an output's stream
/// slot) and its post-mix class (an output's endpoint slot), render section 12.
const EQUALIZER_APO: [&str; 2] = ["{eacd2258-fcac-4ff4-b36d-419e924a6d79}", "{ec1cc9ce-faed-4822-828a-82a81a6f018f}"];
/// Where Equalizer APO keeps an endpoint's original objects, one subkey per
/// endpoint GUID (render section 12).
pub const EQUALIZER_APO_KEY: &str = r"SOFTWARE\EqualizerAPO\Child APOs";
/// Windows' own objects on outputs (render section 12): kept, and joined, as the
/// driver's are. The Bluetooth stream object and its page, the stream and mode
/// objects Windows 11 22H2 offers to drivers, the hardware-effects proxy.
const WINDOWS_OBJECTS: [&str; 5] = [
    "{62dc1a93-ae24-464c-a43e-452f824c4250}",
    "{5860e1c5-f95c-4a7a-8ec8-8aef24f379a1}",
    "{c9453e73-8c5c-4463-9984-af8bab2f5447}",
    "{13ab3ebd-137e-4903-9d89-60be8277fd17}",
    "{889c03c8-abad-4004-bf0a-bc7bb825e166}",
];
/// The effect values that name objects in an output's slots, whose classes are
/// told apart before Candela joins (render sections 4.4 and 10.3): the old
/// pre-mix and post-mix slots, the stream, mode and endpoint slots with their
/// lists, and the offload slots with theirs. FX,3 (the Enhancements tab's page)
/// names no object.
const SLOT_VALUES: [u32; 12] = [1, 2, 5, 6, 7, 11, 12, 13, 14, 15, 19, 20];
/// The offload slots and their lists: never touched; objects in them mean that
/// offloaded playback bypasses Candela (render section 2.5).
const OFFLOAD_VALUES: [u32; 4] = [11, 12, 19, 20];
/// The combined Bluetooth endpoint's marker among an output's properties (render
/// variant H). Its presence is what counts: the descriptions give no type or
/// value for it (render section 14).
pub const COMBINED_BLUETOOTH: &str = "{b3f8fa53-0004-438e-9003-51a46e139bfc},41";
/// The engine's device format among an endpoint's properties (render variant I):
/// a blob with an 8-byte header, then a wave format structure (capture section
/// 5.5).
pub const DEVICE_FORMAT: &str = "{f19f064d-082c-4e27-bc73-6882a1bb8e4c},0";
/// The sub formats of 32-bit float and of integer PCM, as their 16 bytes are
/// stored (render section 2.9): only these two are plain sound.
const FLOAT_FORMAT: [u8; 16] = [3, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];
const PCM_FORMAT: [u8; 16] = [1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];
/// The value by which Windows links one of its effect packs (Voice Clarity on the
/// owner's microphone) to an endpoint: text naming the pack's software device
/// (capture sections 2.4 and 12). Read, never written.
pub const EFFECT_PACK: &str = "{9e6136e0-57ab-4949-b57a-3627be142855},100";
/// The stores a settings context keeps under the effects key (capture section
/// 6.6): its only subkeys where Windows' effect pack keeps its settings.
const STORES: [&str; 3] = ["Default", "User", "Volatile"];
/// An empty slot (section 4.4).
const NO_CLASS: &str = "{00000000-0000-0000-0000-000000000000}";
/// I Audio Processing Object's interface id, as section 13.4 writes it.
const APO_INTERFACE: &str = "{FD7F2B29-24D0-4B5C-B177-592C39F9CA10}";
/// The protected-mode value as the button found it, in the microphones' `Backup`
/// key: the one record for microphones and outputs (render section 3.4).
pub const PROTECTED_RECORD: &str = "ProtectedAudio";
/// The plugin's files in its folder start with this: one DLL for microphones and
/// outputs (render section 4.7, open question 17), still named as the capture
/// plugin was, so an update finds the older files.
pub const PLUGIN_PREFIX: &str = "candela_capture_apo_";
/// The first Windows build with composite lists: Windows 10 1803 (section 2.1).
pub const MIN_BUILD: u32 = 17134;

/// The values of the engine's list entry (section 4.7).
const LIST_VALUES: [&str; 12] = [
    "FriendlyName",
    "Copyright",
    "MajorVersion",
    "MinorVersion",
    "Flags",
    "MinInputConnections",
    "MaxInputConnections",
    "MinOutputConnections",
    "MaxOutputConnections",
    "MaxInstances",
    "NumAPOInterfaces",
    "APOInterface0",
];

/// A registry value: its type and its bytes, exactly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub kind: u32,
    pub data: Vec<u8>,
}

fn bytes(units: impl Iterator<Item = u16>) -> Vec<u8> {
    units.flat_map(u16::to_le_bytes).collect()
}

impl Value {
    /// `REG_SZ`: UTF-16 with its terminating zero.
    pub fn text(s: &str) -> Value {
        Value { kind: REG_SZ, data: bytes(s.encode_utf16().chain([0])) }
    }

    /// `REG_MULTI_SZ` as section 13.2 stores it: each string followed by a zero,
    /// and one more zero after the last.
    pub fn multi<S: AsRef<str>>(list: &[S]) -> Value {
        let units = list.iter().flat_map(|s| s.as_ref().encode_utf16().chain([0])).chain([0]);
        Value { kind: REG_MULTI_SZ, data: bytes(units) }
    }

    pub fn dword(n: u32) -> Value {
        Value { kind: REG_DWORD, data: n.to_le_bytes().to_vec() }
    }

    pub fn qword(n: u64) -> Value {
        Value { kind: REG_QWORD, data: n.to_le_bytes().to_vec() }
    }

    fn units(&self) -> Vec<u16> {
        self.data.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect()
    }

    /// The text of a `REG_SZ` (or expandable) value, up to its first zero.
    pub fn as_text(&self) -> Option<String> {
        if self.kind != REG_SZ && self.kind != REG_EXPAND_SZ {
            return None;
        }
        let units = self.units();
        let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..end]))
    }

    /// The strings of a `REG_MULTI_SZ` value, up to the first empty one.
    pub fn as_multi(&self) -> Option<Vec<String>> {
        if self.kind != REG_MULTI_SZ {
            return None;
        }
        let units = self.units();
        Some(units.split(|u| *u == 0).take_while(|s| !s.is_empty()).map(String::from_utf16_lossy).collect())
    }

    pub fn as_dword(&self) -> Option<u32> {
        if self.kind != REG_DWORD {
            return None;
        }
        <[u8; 4]>::try_from(self.data.as_slice()).ok().map(u32::from_le_bytes)
    }
}

/// How the backup keeps a value Candela may change, exactly: `REG_BINARY`, a 0
/// for "there was none", or a 1, the type (u32, little-endian) and the data.
pub fn record(v: Option<&Value>) -> Value {
    let data = match v {
        None => vec![0],
        Some(v) => [&[1u8][..], &v.kind.to_le_bytes(), &v.data].concat(),
    };
    Value { kind: REG_BINARY, data }
}

/// A value [`record`] kept: `Some(None)` for "there was none", `None` if it
/// isn't a record.
pub fn unrecord(v: &Value) -> Option<Option<Value>> {
    if v.kind != REG_BINARY {
        return None;
    }
    match v.data.split_first()? {
        (0, []) => Some(None),
        (1, rest) if rest.len() >= 4 => {
            let kind = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
            Some(Some(Value { kind, data: rest[4..].to_vec() }))
        }
        _ => None,
    }
}

/// Whether `s` is a GUID in braces.
pub fn is_guid(s: &str) -> bool {
    s.len() == 38
        && s.char_indices().all(|(i, c)| match i {
            0 => c == '{',
            37 => c == '}',
            9 | 14 | 19 | 24 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

fn at(flow: Flow) -> usize {
    match flow {
        Flow::Capture => 0,
        Flow::Render => 1,
    }
}

fn slot_at(slot: Slot) -> usize {
    match slot {
        Slot::Endpoint => 0,
        Slot::Stream => 1,
    }
}

fn other(flow: Flow) -> Flow {
    match flow {
        Flow::Capture => Flow::Render,
        Flow::Render => Flow::Capture,
    }
}

/// An endpoint, from its id string (section 4.3): a microphone's starts with
/// `{0.0.1.00000000}.`, an output's with `{0.0.0.00000000}.`, and the endpoint
/// GUID follows. Nothing else makes one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    flow: Flow,
    id: String,
    guid: String,
}

impl Endpoint {
    pub fn parse(id: &str) -> Option<Endpoint> {
        Flow::BOTH.into_iter().find_map(|flow| {
            let guid = id.strip_prefix(flow.prefix())?;
            is_guid(guid).then(|| Endpoint { flow, id: id.to_string(), guid: guid.to_ascii_lowercase() })
        })
    }

    /// A microphone or an output.
    pub fn flow(&self) -> Flow {
        self.flow
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// Its GUID, lower case, in braces: the name of its key and of its values in
    /// Candela's `Settings` and `Status` keys.
    pub fn guid(&self) -> &str {
        &self.guid
    }

    pub fn key(&self) -> String {
        endpoint_key(self.flow, &self.guid)
    }

    pub fn fx(&self) -> String {
        fx_key(self.flow, &self.guid)
    }

    /// Its property store's key (section 4.3).
    pub fn properties(&self) -> String {
        format!(r"{}\Properties", self.key())
    }

    pub fn backup(&self) -> String {
        backup_key(self.flow, &self.guid)
    }
}

/// Where the endpoints of `flow` are.
pub fn devices(flow: Flow) -> &'static str {
    match flow {
        Flow::Capture => CAPTURE,
        Flow::Render => RENDER,
    }
}

fn endpoint_key(flow: Flow, guid: &str) -> String {
    format!(r"{}\{guid}", devices(flow))
}

fn fx_key(flow: Flow, guid: &str) -> String {
    format!(r"{}\{guid}\FxProperties", devices(flow))
}

fn backup_key(flow: Flow, guid: &str) -> String {
    format!(r"{}\{guid}", flow.backup_key())
}

fn class_key(class: &str) -> String {
    format!(r"{CLASSES}\{class}")
}

pub fn server_key(class: &str) -> String {
    format!(r"{CLASSES}\{class}\InprocServer32")
}

fn list_key(class: &str) -> String {
    format!(r"{APO_LIST}\{class}")
}

/// A slot's three values (section 4.4): classic class id, composite list, mode
/// list.
struct Names {
    classic: String,
    list: String,
    modes: String,
}

fn names(slot: Slot) -> Names {
    let (classic, list, modes) = match slot {
        Slot::Endpoint => (7, 15, 7),
        Slot::Stream => (5, 13, 5),
    };
    Names { classic: format!("{FX},{classic}"), list: format!("{FX},{list}"), modes: format!("{MODES},{modes}") }
}

/// Which of a slot's three values a value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Classic,
    List,
    Modes,
}

/// The slot and the part of it that value `name` is, if it is one of the six
/// values Candela may write.
fn part_of(name: &str) -> Option<(Slot, Part)> {
    Slot::BOTH.into_iter().find_map(|s| {
        let n = names(s);
        [(n.classic, Part::Classic), (n.list, Part::List), (n.modes, Part::Modes)]
            .into_iter()
            .find(|(w, _)| w.eq_ignore_ascii_case(name))
            .map(|(_, p)| (s, p))
    })
}

/// The six values Candela may write: FX,7, FX,15 and MODES,7, and in the
/// fallback FX,5, FX,13 and MODES,5. Never FX,1, FX,2, FX,3, FX,6, FX,14, the
/// offload slots or their lists, or MODES,6.
pub fn writable(name: &str) -> bool {
    part_of(name).is_some()
}

fn find<'a>(values: &'a [(String, Value)], name: &str) -> Option<&'a Value> {
    values.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v)
}

/// An object in a slot: a class id, not empty and not all zeros.
fn is_object(s: &str) -> bool {
    !s.trim().is_empty() && !s.trim().eq_ignore_ascii_case(NO_CLASS)
}

/// The objects value `v` names, in its order (a classic value's one, a list's
/// entries), trimmed; `None` for a value of a type a slot doesn't hold.
fn objects(v: &Value) -> Option<Vec<String>> {
    let all = match (v.as_text(), v.as_multi()) {
        (Some(t), _) => vec![t],
        (_, Some(list)) => list,
        _ => return None,
    };
    Some(all.into_iter().map(|s| s.trim().to_string()).filter(|s| is_object(s)).collect())
}

/// Whether value `v` names class `class` (a classic value or a list entry).
fn names_class(v: &Value, class: &str) -> bool {
    v.as_text().is_some_and(|t| t.trim().eq_ignore_ascii_case(class))
        || v.as_multi().is_some_and(|l| l.iter().any(|t| t.trim().eq_ignore_ascii_case(class)))
}

/// Whether any of `values` names class `class`.
pub fn mentions(values: &[(String, Value)], class: &str) -> bool {
    values.iter().any(|(_, v)| names_class(v, class))
}

/// What Candela writes into one slot (sections 2.4, 13.2, 13.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotPlan {
    pub slot: Slot,
    /// B, C or D (section 2.4).
    pub variant: char,
    /// The slot's three values as found (for the backup).
    pub before: Vec<(String, Option<Value>)>,
    pub writes: Vec<(String, Value)>,
}

/// Why a slot can't be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unusable {
    /// It holds objects but no mode list: they are there for discovery only (F).
    DiscoveryOnly,
    /// Its mode list lacks the default mode (not understood).
    NoDefaultMode,
    /// A value of a type the description doesn't explain.
    Odd(String),
}

/// What to write into `slot` of an endpoint of `flow` whose effects key holds
/// `values`, for class `class` (B, C or D), or why the slot can't be used.
/// Candela goes first in an output's endpoint list, so that the driver's
/// endpoint objects (speaker protection among them) keep the last word, and last
/// in every other list (render section 2.4).
pub fn plan_slot(values: &[(String, Value)], flow: Flow, slot: Slot, class: &str) -> Result<SlotPlan, Unusable> {
    let n = names(slot);
    let classic = find(values, &n.classic);
    let list = find(values, &n.list);
    let modes = find(values, &n.modes);
    let odd = |name: &str| Unusable::Odd(format!("{name} has a type Candela doesn't know there"));
    let classic_text = classic.map(|v| v.as_text().ok_or_else(|| odd(&n.classic))).transpose()?;
    let list_entries = list.map(|v| v.as_multi().ok_or_else(|| odd(&n.list))).transpose()?;
    let mode_entries = modes.map(|v| v.as_multi().ok_or_else(|| odd(&n.modes))).transpose()?;
    let listed = list_entries.iter().flatten().any(|s| is_object(s));
    let vendor = classic_text.filter(|s| is_object(s));
    let has_default = mode_entries.map(|m| m.iter().any(|s| s.trim().eq_ignore_ascii_case(DEFAULT_MODE)));
    let before = vec![(n.classic.clone(), classic.cloned()), (n.list.clone(), list.cloned()), (n.modes.clone(), modes.cloned())];
    let first = flow == Flow::Render && slot == Slot::Endpoint;
    let mut writes = Vec::new();
    // Candela's class id is always written first: a job stopped half-way has
    // then either written nothing or something with Candela's id in it.
    let variant = if !listed && vendor.is_none() {
        if has_default == Some(false) {
            return Err(Unusable::NoDefaultMode);
        }
        writes.push((n.list, Value::multi(&[class])));
        writes.push((n.classic, Value::text(class)));
        if modes.is_none() {
            writes.push((n.modes, Value::multi(&[DEFAULT_MODE])));
        }
        'B'
    } else {
        match has_default {
            None => return Err(Unusable::DiscoveryOnly),
            Some(false) => return Err(Unusable::NoDefaultMode),
            Some(true) => {}
        }
        if listed {
            let mut all = list_entries.unwrap_or_default();
            if first {
                all.insert(0, class.to_string());
            } else {
                all.push(class.to_string());
            }
            writes.push((n.list, Value::multi(&all)));
            'D'
        } else {
            let vendor = vendor.unwrap_or_default();
            let list = if first { [class, vendor.as_str()] } else { [vendor.as_str(), class] };
            writes.push((n.list, Value::multi(&list)));
            'C'
        }
    };
    Ok(SlotPlan { slot, variant, before, writes })
}

/// The two permissions Candela grants (section 4.8) for each kind of device, and
/// no other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grant {
    /// On a `Settings` key only, not inherited: the interactive users (S-1-5-4)
    /// may query and set values and be notified of changes.
    SettingsForUsers,
    /// On a `Status` key only, not inherited: Windows Audio's service identifier
    /// (`NT SERVICE\Audiosrv`) and LOCAL SERVICE (S-1-5-19, open question 6's
    /// fallback) may set values.
    StatusForAudio,
}

/// Why copying the plugin into its folder failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// `candela_apo.dll` isn't next to Candela, or isn't the one this build made.
    NoPlugin(String),
    /// The folder (or one above it) is one an account could change without
    /// administrator rights.
    Unsafe(String),
    Failed(String),
}

/// What the check after a restart found (section 7.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verified {
    /// The plugin reported a lock on the endpoint's stream (on an output: at the
    /// mix format, with the processed blocks going up): it processes.
    Loaded,
    /// The plugin reported in (the engine made it), but no lock: it doesn't
    /// process in this slot.
    Created,
    /// Nothing came within 3 seconds: the engine didn't make the plugin.
    NoStatus,
    /// Windows turned the endpoint's effects off meanwhile.
    SwitchedOff,
    /// No stream could be opened on the device to check (another app may hold
    /// it for itself; on an output, Windows says that it does), so whether the
    /// plugin works is unknown.
    NoStream,
    /// An output: Windows couldn't open or start a stream on it, which counts as
    /// the plugin breaking it for every app (render section 7.5).
    PlaybackFailed,
}

/// An output's mix format, as far as the checks compare it (render section 7.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MixFormat {
    pub rate: u32,
    pub channels: u32,
    pub mask: u32,
}

/// The machine, as the jobs see it. Paths are below `HKLM`.
pub trait Machine {
    fn key_exists(&self, path: &str) -> Result<bool, String>;
    fn subkeys(&self, path: &str) -> Result<Vec<String>, String>;
    /// Every value of key `path` (none when the key doesn't exist).
    fn values(&self, path: &str) -> Result<Vec<(String, Value)>, String>;
    fn read(&self, path: &str, name: &str) -> Result<Option<Value>, String>;
    /// Sets value `name` (`""`: the default value) of key `path`, which exists.
    fn write(&mut self, path: &str, name: &str, value: &Value) -> Result<(), String>;
    fn delete_value(&mut self, path: &str, name: &str) -> Result<(), String>;
    /// Makes key `path` (and those above it) if missing, then gives it `grant`.
    fn create_key(&mut self, path: &str, grant: Option<Grant>) -> Result<(), String>;
    /// Deletes key `path` and everything below it.
    fn delete_tree(&mut self, path: &str) -> Result<(), String>;
    /// The plugin's folder (`<Program Files>\Candela\apo`).
    fn plugin_dir(&self) -> Result<String, String>;
    /// The files in it.
    fn plugin_files(&self) -> Result<Vec<String>, String>;
    /// Copies this build's plugin into the folder as `file` (nothing if it is
    /// there already), checking it and the folder.
    fn install_plugin(&mut self, file: &str) -> Result<(), Install>;
    /// Deletes `file` from the folder; `Ok(false)`: in use, deleted at the next
    /// restart of Windows.
    fn delete_plugin(&mut self, file: &str) -> Result<bool, String>;
    /// Deletes the folder if it's empty.
    fn remove_plugin_dir(&mut self) -> Result<(), String>;
    /// The endpoint's "Audio enhancements" switch (EP,5), read, never written: 1
    /// means off.
    fn effects_switch(&self, endpoint: &Endpoint) -> Option<u32>;
    /// Restarts Windows Audio and the services that depend on it, never Audio
    /// Endpoint Builder (section 7.6).
    fn restart_audio(&mut self) -> Result<(), String>;
    /// Opens a stream on the endpoint for a moment (an output plays silence) and
    /// waits for the plugin's status written at `since_ms` or later (section 7.5).
    fn verify(&mut self, endpoint: &Endpoint, since_ms: u64) -> Verified;
    /// Windows' build number, if it can be read.
    fn windows_build(&self) -> Option<u32>;
    /// Milliseconds since 1970.
    fn now_ms(&self) -> u64;
    /// The Windows folder (`C:\Windows`), whose `System32` holds Windows' and the
    /// drivers' objects (render section 10.3).
    fn windows_dir(&self) -> Result<String, String>;
    /// An output's mix format, if it can be read.
    fn mix_format(&self, endpoint: &Endpoint) -> Option<MixFormat>;
    /// The ids of the default outputs, for playback and for communications.
    fn default_outputs(&self) -> Vec<String>;
}

/// The ids and the file a job works with.
#[derive(Clone, Debug)]
pub struct Ctx {
    /// Each kind's endpoint-slot and stream-slot class ids, as the registry
    /// writes them: the microphones' (`[0]`), then the outputs' (`[1]`).
    pub classes: [[String; 2]; 2],
    /// The plugin's file name in its folder, for this build (section 7.7).
    pub plugin_file: String,
}

impl Ctx {
    pub fn new(plugin_file: String) -> Ctx {
        Ctx { classes: Flow::BOTH.map(|f| Slot::BOTH.map(|s| f.class_text(s).to_string())), plugin_file }
    }

    fn of(&self, flow: Flow) -> &[String; 2] {
        &self.classes[at(flow)]
    }

    fn class(&self, flow: Flow, slot: Slot) -> &str {
        &self.of(flow)[slot_at(slot)]
    }

    /// Whether `s` is one of `flow`'s two classes.
    fn is_candela(&self, flow: Flow, s: &str) -> bool {
        self.of(flow).iter().any(|c| c.eq_ignore_ascii_case(s.trim()))
    }

    /// Whether `s` is one of Candela's four classes.
    fn is_ours(&self, s: &str) -> bool {
        self.classes.iter().flatten().any(|c| c.eq_ignore_ascii_case(s.trim()))
    }

    /// Whether the effect values Candela writes (of one endpoint of `flow`) name
    /// one of `flow`'s classes.
    pub fn named_in(&self, flow: Flow, values: &[(String, Value)]) -> bool {
        values.iter().any(|(n, v)| writable(n) && self.of(flow).iter().any(|c| names_class(v, c)))
    }
}

/// What may change, decided in one place.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    /// The endpoints (kind, GUID) whose effect values may change.
    endpoints: Vec<(Flow, String)>,
    /// Candela's four classes, as [`Ctx::classes`].
    classes: [[String; 2]; 2],
    /// The protected-mode value may change (the button, and putting back what it
    /// found).
    protected: bool,
}

fn under(path: &str, root: &str) -> bool {
    let (p, r) = (path.to_ascii_lowercase(), root.to_ascii_lowercase());
    p == r || p.starts_with(&format!("{r}\\"))
}

/// Under Candela's own keys, for microphones or for outputs.
fn own(path: &str) -> bool {
    Flow::BOTH.into_iter().any(|f| under(path, f.own_key()))
}

impl Policy {
    pub fn new(ctx: &Ctx, endpoints: &[(Flow, &str)]) -> Policy {
        Policy {
            endpoints: endpoints.iter().map(|(f, g)| (*f, g.to_ascii_lowercase())).collect(),
            classes: ctx.classes.clone(),
            protected: false,
        }
    }

    fn class_keys(&self, path: &str) -> bool {
        self.classes.iter().flatten().any(|c| [class_key(c), server_key(c), list_key(c)].iter().any(|k| k.eq_ignore_ascii_case(path)))
    }

    /// The kind of the chosen endpoint whose effects key `path` is.
    fn endpoint_of(&self, path: &str) -> Option<Flow> {
        self.endpoints.iter().find(|(f, g)| fx_key(*f, g).eq_ignore_ascii_case(path)).map(|(f, _)| *f)
    }

    /// Whether value `name` of key `path` may change.
    pub fn value(&self, path: &str, name: &str) -> Result<(), String> {
        let ok = (self.endpoint_of(path).is_some() && writable(name))
            || own(path)
            || self.classes.iter().flatten().any(|c| class_key(c).eq_ignore_ascii_case(path) && name.is_empty())
            || self.classes.iter().flatten().any(|c| {
                server_key(c).eq_ignore_ascii_case(path) && (name.is_empty() || name.eq_ignore_ascii_case("ThreadingModel"))
            })
            || self.classes.iter().flatten().any(|c| {
                list_key(c).eq_ignore_ascii_case(path) && LIST_VALUES.iter().any(|v| v.eq_ignore_ascii_case(name))
            })
            || (self.protected && path.eq_ignore_ascii_case(AUDIO_KEY) && name.eq_ignore_ascii_case(PROTECTED));
        if ok { Ok(()) } else { Err(format!(r"Candela doesn't change HKLM\{path} ({name:?})")) }
    }

    /// Whether key `path` may be made or deleted: Candela's own and its class
    /// keys only.
    pub fn key(&self, path: &str) -> Result<(), String> {
        if own(path) || self.class_keys(path) {
            Ok(())
        } else {
            Err(format!(r"Candela doesn't make or delete HKLM\{path}"))
        }
    }

    pub fn grant(&self, path: &str, grant: Grant) -> Result<(), String> {
        let ok = Flow::BOTH.into_iter().any(|f| {
            let key = match grant {
                Grant::SettingsForUsers => f.settings_key(),
                Grant::StatusForAudio => f.status_key(),
            };
            path.eq_ignore_ascii_case(key)
        });
        if ok { Ok(()) } else { Err(format!(r"Candela grants nothing on HKLM\{path}")) }
    }

    /// Whether slot value `name` of an endpoint of `flow` may become `new`
    /// (`None`: deleted), its effects key holding `values` now (section 11 of
    /// both descriptions):
    ///
    /// - a mode list changes only while nothing but Candela is in its slot: the
    ///   list is every object's in the slot;
    /// - a classic value keeps the object it names, unless that is Candela's;
    /// - what the slot runs keeps the other objects, in their order: its list
    ///   once that holds objects, else its classic value (whichever the engine
    ///   prefers, render open question 3, the driver's objects stay in it);
    /// - Candela's own object sits first in an output's endpoint list (in front of
    ///   the driver's, never behind its speaker protection) and last in every
    ///   other list.
    ///
    /// A value of a type the description doesn't explain blocks every change in
    /// its slot.
    fn slot_change(&self, flow: Flow, name: &str, values: &[(String, Value)], new: Option<&Value>) -> Result<(), String> {
        let Some((slot, part)) = part_of(name) else {
            return Err(format!("Candela doesn't change {name}"));
        };
        let refuse = |why: &str| Err(format!("Candela doesn't change {name} so: {why}"));
        let n = names(slot);
        let ours = |s: &str| self.classes.iter().flatten().any(|c| c.eq_ignore_ascii_case(s));
        let others = |o: &[String]| o.iter().filter(|s| !ours(s)).map(|s| s.to_ascii_lowercase()).collect::<Vec<_>>();
        let mut after: Vec<(String, Value)> = values.iter().filter(|(k, _)| !k.eq_ignore_ascii_case(name)).cloned().collect();
        if let Some(v) = new {
            after.push((name.to_string(), v.clone()));
        }
        let held = |vals: &[(String, Value)], value: &str| find(vals, value).map_or(Some(Vec::new()), objects);
        let (Some(classic), Some(list), Some(classic_after), Some(list_after)) =
            (held(values, &n.classic), held(values, &n.list), held(&after, &n.classic), held(&after, &n.list))
        else {
            return refuse("its slot holds a value of a type Candela doesn't know");
        };
        if part == Part::Modes {
            if !others(&classic).is_empty() || !others(&list).is_empty() {
                return refuse("other objects are in its slot, and the mode list is theirs too");
            }
            return Ok(());
        }
        if others(&classic) != others(&classic_after) {
            return refuse("another object's classic value stays as it is");
        }
        let runs = |classic: &[String], list: &[String]| others(if list.is_empty() { classic } else { list });
        if runs(&classic, &list) != runs(&classic_after, &list_after) {
            return refuse("the driver's and other objects stay in the slot, in their order");
        }
        let mine = &self.classes[at(flow)][slot_at(slot)];
        if part == Part::List
            && let Some(place) = list_after.iter().position(|s| s.eq_ignore_ascii_case(mine))
        {
            let first = flow == Flow::Render && slot == Slot::Endpoint;
            if first && place != 0 {
                return refuse("Candela goes first in an output's endpoint list");
            }
            if !first && place + 1 != list_after.len() {
                return refuse("Candela goes last in this list");
            }
        }
        Ok(())
    }
}

/// The machine behind the [`Policy`]: every change is checked first, and
/// refused (unchanged) if the descriptions don't allow it.
pub struct Guarded<'a> {
    m: &'a mut dyn Machine,
    pub policy: Policy,
    /// An endpoint's effect values changed since Windows Audio last restarted:
    /// the engine still runs the old ones.
    restart_owed: bool,
}

impl<'a> Guarded<'a> {
    pub fn new(m: &'a mut dyn Machine, policy: Policy) -> Guarded<'a> {
        Guarded { m, policy, restart_owed: false }
    }

    pub fn machine(&self) -> &dyn Machine {
        &*self.m
    }

    fn touches_endpoints(&mut self, path: &str) {
        if under(path, CAPTURE) || under(path, RENDER) {
            self.restart_owed = true;
        }
    }

    /// Checks a change of an endpoint's slot value against the slot as it is.
    fn slot_change(&self, path: &str, name: &str, new: Option<&Value>) -> Result<(), String> {
        match self.policy.endpoint_of(path) {
            Some(flow) => self.policy.slot_change(flow, name, &self.m.values(path)?, new),
            None => Ok(()),
        }
    }

    pub fn write(&mut self, path: &str, name: &str, value: &Value) -> Result<(), String> {
        self.policy.value(path, name)?;
        self.slot_change(path, name, Some(value))?;
        self.touches_endpoints(path);
        self.m.write(path, name, value)
    }

    /// Deletes value `name` of `path`, if it is there.
    pub fn delete_value(&mut self, path: &str, name: &str) -> Result<(), String> {
        self.policy.value(path, name)?;
        if self.m.read(path, name)?.is_none() {
            return Ok(());
        }
        self.slot_change(path, name, None)?;
        self.touches_endpoints(path);
        self.m.delete_value(path, name)
    }

    pub fn create_key(&mut self, path: &str, grant: Option<Grant>) -> Result<(), String> {
        self.policy.key(path)?;
        if let Some(g) = grant {
            self.policy.grant(path, g)?;
        }
        if grant.is_none() && self.m.key_exists(path)? {
            return Ok(());
        }
        self.m.create_key(path, grant)
    }

    /// Deletes key `path` and what's below it, if it is there.
    pub fn delete_tree(&mut self, path: &str) -> Result<(), String> {
        self.policy.key(path)?;
        if !self.m.key_exists(path)? {
            return Ok(());
        }
        self.m.delete_tree(path)
    }

    /// Deletes `HKLM\SOFTWARE\Candela` if nothing is in it any more.
    fn delete_candela_key_if_empty(&mut self) -> Result<(), String> {
        if empty_candela_key(&*self.m)? {
            self.m.delete_tree(CANDELA_KEY)?;
        }
        Ok(())
    }

    fn restart_audio(&mut self) -> Result<(), String> {
        self.m.restart_audio()?;
        self.restart_owed = false;
        Ok(())
    }

    /// Restarts Windows Audio and checks that the plugin processes on `e`.
    fn restart_and_verify(&mut self, e: &Endpoint) -> Result<Verified, String> {
        let since = self.m.now_ms();
        self.restart_audio()?;
        Ok(self.m.verify(e, since))
    }
}

/// How a job ended: the elevated helper's exit code, which the service reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    /// Added and verified, or removed.
    Done = 0,
    /// Something failed on the way; what Candela changed is undone.
    Failed = 1,
    /// The endpoint has no effects key (variant A).
    NoEffectsKey = 2,
    /// The settings-framework layout (variant E).
    SettingsFramework = 3,
    /// Equalizer APO is on this endpoint (its classes, or its record of the
    /// endpoint's original objects).
    EqualizerApo = 4,
    /// Neither slot can be used (variant F without a usable stream slot).
    NoUsableSlot = 5,
    /// The engine didn't make the plugin, and Windows' protected audio is on:
    /// undone; the card offers the button.
    Blocked = 6,
    /// The plugin didn't process (with protected audio off, or made but never
    /// locked): undone.
    NotLoaded = 7,
    /// No such endpoint, or it isn't connected.
    NoEndpoint = 8,
    /// `candela_apo.dll` is missing or isn't this build's.
    NoPlugin = 9,
    /// The endpoint's "Audio enhancements" are off.
    EffectsOff = 10,
    /// The plugin's folder isn't one only administrators can change.
    UnsafeFolder = 11,
    /// Windows turned the endpoint's effects off while checking: undone.
    SwitchedOff = 12,
    /// Candela's class is on the endpoint without Candela's record of it, or the
    /// other kind's class is (a microphone's on an output, or the other way).
    NotUnderstood = 13,
    /// Windows' audio key isn't there to hold the protected-mode value.
    NoAudioKey = 14,
    /// Windows is older than Windows 10 1803.
    OldWindows = 15,
    /// No stream could be opened on the microphone, or the output, to check the
    /// plugin (another program may hold the device for itself): undone.
    NotChecked = 16,
    /// Another program's effects are on this output (render variant G).
    AddOn = 17,
    /// The output is set to send a coded format (render variant I).
    CodedFormat = 18,
    /// Windows couldn't play to the output with the plugin on it: undone.
    PlaybackFailed = 19,
    /// The plugin ran, but afterwards the output's other effects, its mix format
    /// or the default outputs weren't as before (render section 7.5): undone.
    NotAsBefore = 20,
    /// Wrong arguments.
    Usage = 64,
}

impl Code {
    pub const ALL: [Code; 22] = [
        Code::Done,
        Code::Failed,
        Code::NoEffectsKey,
        Code::SettingsFramework,
        Code::EqualizerApo,
        Code::NoUsableSlot,
        Code::Blocked,
        Code::NotLoaded,
        Code::NoEndpoint,
        Code::NoPlugin,
        Code::EffectsOff,
        Code::UnsafeFolder,
        Code::SwitchedOff,
        Code::NotUnderstood,
        Code::NoAudioKey,
        Code::OldWindows,
        Code::NotChecked,
        Code::AddOn,
        Code::CodedFormat,
        Code::PlaybackFailed,
        Code::NotAsBefore,
        Code::Usage,
    ];

    pub fn from_exit(code: u32) -> Option<Code> {
        Code::ALL.into_iter().find(|c| *c as u32 == code)
    }
}

/// Who put a class into an output's slot (render section 10.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Candela (any of its four classes).
    Candela,
    /// Windows or the device's driver: kept, and joined.
    Driver,
    /// Another program (variant G), by the name the card gives it.
    AddOn(String),
}

/// Whether DLL path `path`, as registered, lies in the Windows folder's
/// `System32` (the driver store included), the Windows folder being `windows`
/// (render section 10.3). Only the two variables that name the Windows folder are
/// understood. Any other variable, a bare file name, `.` or `..`, a `\\?\` path:
/// elsewhere, which refuses the output, the safe side where the description is
/// silent (render section 14).
pub fn in_system32(path: &str, windows: &str) -> bool {
    let windows = windows.trim().trim_end_matches('\\').to_ascii_lowercase();
    if windows.is_empty() {
        return false;
    }
    let path = path.trim().trim_matches('"').replace('/', "\\").to_ascii_lowercase();
    let path = ["%systemroot%", "%windir%"]
        .into_iter()
        .find_map(|v| path.strip_prefix(v).map(|rest| format!("{windows}{rest}")))
        .unwrap_or(path);
    if path.contains('%') || path.split('\\').any(|part| part == "." || part == "..") {
        return false;
    }
    path.strip_prefix(&format!("{windows}\\system32\\")).is_some_and(|file| !file.is_empty() && !file.ends_with('\\'))
}

/// Where class `class`, found in an output's slot, comes from (render section
/// 10.3), the Windows folder being `windows`: Candela's classes; Windows' own
/// objects; a driver's (a DLL in `System32`, the driver store included, or no
/// registration under `HKLM\SOFTWARE\Classes\CLSID` at all, as a driver package
/// registers its classes under the device); else another program's.
pub fn origin(m: &dyn Machine, ctx: &Ctx, class: &str, windows: &str) -> Result<Origin, String> {
    let class = class.trim();
    if ctx.is_ours(class) {
        return Ok(Origin::Candela);
    }
    if WINDOWS_OBJECTS.iter().any(|w| w.eq_ignore_ascii_case(class)) {
        return Ok(Origin::Driver);
    }
    // Something other than a class id isn't understood: never joined.
    if !is_guid(class) {
        return Ok(Origin::AddOn(class.to_string()));
    }
    let dll = match m.read(&server_key(class), "")? {
        None => return Ok(Origin::Driver),
        Some(v) => match v.as_text() {
            // No DLL registered machine-wide: nothing an add-on could load from.
            Some(t) if t.trim().is_empty() => return Ok(Origin::Driver),
            Some(t) => t,
            // A registration of a type the description doesn't explain.
            None => String::new(),
        },
    };
    if !dll.is_empty() && in_system32(&dll, windows) {
        return Ok(Origin::Driver);
    }
    Ok(Origin::AddOn(program_name(m, class, &dll)?))
}

/// What the card calls another program's class: its name in the engine's list or
/// in its class registration, else its DLL's file name, else the class id.
fn program_name(m: &dyn Machine, class: &str, dll: &str) -> Result<String, String> {
    for (key, value) in [(list_key(class), "FriendlyName"), (class_key(class), "")] {
        if let Some(name) = m.read(&key, value)?.and_then(|v| v.as_text()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) {
            return Ok(name);
        }
    }
    let file = dll.trim().trim_matches('"').rsplit(['\\', '/']).next().unwrap_or_default().trim();
    Ok(if file.is_empty() { class.to_string() } else { file.to_string() })
}

/// The first object in an output's slots (effect values `values`) that another
/// program put there, by its name (variant G); `None` when every object is
/// Candela's, Windows' or the driver's.
fn add_on(m: &dyn Machine, ctx: &Ctx, values: &[(String, Value)]) -> Result<Option<String>, String> {
    let windows = m.windows_dir()?;
    for pid in SLOT_VALUES {
        let Some(v) = find(values, &format!("{FX},{pid}")) else {
            continue;
        };
        for class in objects(v).unwrap_or_default() {
            if let Origin::AddOn(name) = origin(m, ctx, &class, &windows)? {
                return Ok(Some(name));
            }
        }
    }
    Ok(None)
}

/// The name of the other program whose effects keep Candela off output `e`
/// (after [`Code::AddOn`]), as far as the account running this may read it.
pub fn add_on_name(m: &dyn Machine, ctx: &Ctx, e: &Endpoint) -> Option<String> {
    add_on(m, ctx, &m.values(&e.fx()).ok()?).ok().flatten()
}

/// Whether device format `v` (render variant I) is plain sound, integer PCM or
/// float: an 8-byte header, then a wave format structure whose format tag is PCM
/// (1) or float (3), or extensible (fffe) with the sub format of either.
/// Anything else, or something that can't be read as that, isn't.
fn plain_format(v: &Value) -> bool {
    let Some(f) = v.data.get(8..).filter(|f| v.kind == REG_BINARY && f.len() >= 18) else {
        return false;
    };
    match u16::from_le_bytes([f[0], f[1]]) {
        1 | 3 => true,
        0xfffe => f.get(24..40).is_some_and(|sub| sub == FLOAT_FORMAT || sub == PCM_FORMAT),
        _ => false,
    }
}

/// Whether an output's offload slots hold objects (effect values `values`):
/// offloaded playback then bypasses Candela's effects (render section 2.5).
pub fn offloaded(values: &[(String, Value)]) -> bool {
    OFFLOAD_VALUES.into_iter().any(|pid| find(values, &format!("{FX},{pid}")).and_then(objects).is_some_and(|o| !o.is_empty()))
}

/// Whether Candela's object is still where the add job put it among an output's
/// effect values `values`: first in the endpoint list, last in the stream list
/// (render sections 2.4 and 7.5, the checks at every start). `None` when neither
/// list names it.
pub fn placed(ctx: &Ctx, values: &[(String, Value)]) -> Option<bool> {
    let mut found = None;
    for slot in Slot::BOTH {
        let Some(list) = find(values, &names(slot).list).and_then(objects) else {
            continue;
        };
        if let Some(at) = list.iter().position(|s| s.eq_ignore_ascii_case(ctx.class(Flow::Render, slot))) {
            let right = if slot == Slot::Endpoint { at == 0 } else { at + 1 == list.len() };
            found = Some(found.unwrap_or(true) && right);
        }
    }
    found
}

/// What the checks found on an endpoint: its effect values, and whether it is a
/// combined Bluetooth output (render variant H), which has no endpoint slot.
struct Found {
    values: Vec<(String, Value)>,
    combined: bool,
}

/// The checks before anything changes (section 7.2 of both descriptions):
/// Windows 10 1803 or later; the endpoint exists and is active, has an effects
/// key of the older layout, no Equalizer APO and none of the other kind's
/// classes; an output also no other program's objects in any slot and a device
/// format of plain sound; and the endpoint's effects are on.
fn check(m: &dyn Machine, ctx: &Ctx, e: &Endpoint) -> Result<Found, Code> {
    let failed = |_| Code::Failed;
    if m.windows_build().is_some_and(|b| b < MIN_BUILD) {
        return Err(Code::OldWindows);
    }
    if !m.key_exists(&e.key()).map_err(failed)? {
        return Err(Code::NoEndpoint);
    }
    // 1 is active; disabled devices have shown other high bits (section 4.3).
    let state = m.read(&e.key(), "DeviceState").map_err(failed)?.and_then(|v| v.as_dword());
    if state.is_none_or(|s| s & 0xF != 1) {
        return Err(Code::NoEndpoint);
    }
    if !m.key_exists(&e.fx()).map_err(failed)? {
        return Err(Code::NoEffectsKey);
    }
    // The settings framework keeps its values under context subkeys of the
    // effects key (section 6.6). Any subkey counts as that layout, which version
    // 1 doesn't handle (open question 16), except the settings stores of
    // Windows' own effect pack ([`effect_pack_stores`]).
    let values = m.values(&e.fx()).map_err(failed)?;
    let subkeys = m.subkeys(&e.fx()).map_err(failed)?;
    if !subkeys.is_empty() && !effect_pack_stores(m, &e.fx(), &values, &subkeys) {
        return Err(Code::SettingsFramework);
    }
    let original = format!(r"{EQUALIZER_APO_KEY}\{}", e.guid());
    if EQUALIZER_APO.iter().any(|c| mentions(&values, c)) || m.key_exists(&original).map_err(failed)? {
        return Err(Code::EqualizerApo);
    }
    // Candela never puts a microphone's class on an output, or the other way
    // (render section 10.3): not understood.
    if ctx.of(other(e.flow())).iter().any(|c| mentions(&values, c)) {
        return Err(Code::NotUnderstood);
    }
    let mut combined = false;
    if e.flow() == Flow::Render {
        if add_on(m, ctx, &values).map_err(failed)?.is_some() {
            return Err(Code::AddOn);
        }
        // No device format among the properties: nothing says the output sends
        // a coded format, and the plugin refuses coded formats itself (render
        // section 2.9).
        if m.read(&e.properties(), DEVICE_FORMAT).map_err(failed)?.is_some_and(|v| !plain_format(&v)) {
            return Err(Code::CodedFormat);
        }
        combined = m.read(&e.properties(), COMBINED_BLUETOOTH).map_err(failed)?.is_some();
    }
    if m.effects_switch(e) == Some(1) {
        return Err(Code::EffectsOff);
    }
    Ok(Found { values, combined })
}

/// Whether effect values `values` link one of Windows' effect packs to the
/// endpoint ([`EFFECT_PACK`]): Voice Clarity, which while on most likely takes
/// the place of Candela's object (capture section 12).
pub fn effect_pack(values: &[(String, Value)]) -> bool {
    find(values, EFFECT_PACK).and_then(Value::as_text).is_some_and(|t| !t.trim().is_empty())
}

/// Whether the subkeys `subkeys` of effects key `fx` (values `values`) are no
/// more than the settings stores of Windows' effect pack, as on the owner's
/// microphone (capture section 2.4): the key links an effect pack, and each
/// subkey is a context GUID with no values of its own whose subkeys, at least
/// one, are only `Default`, `User` and `Volatile`, with no subkeys below them.
/// What the stores hold is never read or changed. Anything else, a key among
/// them that can't be read included, is the settings-framework layout (variant
/// E).
fn effect_pack_stores(m: &dyn Machine, fx: &str, values: &[(String, Value)], subkeys: &[String]) -> bool {
    effect_pack(values) && stores_only(m, fx, subkeys).unwrap_or(false)
}

fn stores_only(m: &dyn Machine, fx: &str, subkeys: &[String]) -> Result<bool, String> {
    for context in subkeys {
        let key = format!(r"{fx}\{context}");
        if !is_guid(context) || !m.values(&key)?.is_empty() {
            return Ok(false);
        }
        let stores = m.subkeys(&key)?;
        if stores.is_empty() || !stores.iter().all(|s| STORES.iter().any(|n| n.eq_ignore_ascii_case(s))) {
            return Ok(false);
        }
        for store in &stores {
            if !m.subkeys(&format!(r"{key}\{store}"))?.is_empty() {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// The class registration and the engine-list entry (section 4.7, 13.4).
fn register(g: &mut Guarded<'_>, class: &str, name: &str, path: &str) -> Result<(), String> {
    g.create_key(&class_key(class), None)?;
    g.write(&class_key(class), "", &Value::text(name))?;
    g.create_key(&server_key(class), None)?;
    g.write(&server_key(class), "", &Value::text(path))?;
    g.write(&server_key(class), "ThreadingModel", &Value::text("Both"))?;
    let list = list_key(class);
    g.create_key(&list, None)?;
    g.write(&list, "FriendlyName", &Value::text(name))?;
    g.write(&list, "Copyright", &Value::text(COPYRIGHT))?;
    g.write(&list, "MajorVersion", &Value::dword(MAJOR_VERSION))?;
    g.write(&list, "MinorVersion", &Value::dword(MINOR_VERSION))?;
    g.write(&list, "Flags", &Value::dword(0x0000_000f))?;
    for n in ["MinInputConnections", "MaxInputConnections", "MinOutputConnections", "MaxOutputConnections"] {
        g.write(&list, n, &Value::dword(1))?;
    }
    g.write(&list, "MaxInstances", &Value::dword(0xffff_ffff))?;
    g.write(&list, "NumAPOInterfaces", &Value::dword(1))?;
    g.write(&list, "APOInterface0", &Value::text(APO_INTERFACE))
}

/// The plugin in its folder, all four classes registered to it (one file for
/// microphones and outputs: an update moves both, render section 7.7), and
/// Candela's own keys for `flow` with their two grants.
fn install_shared(g: &mut Guarded<'_>, ctx: &Ctx, flow: Flow) -> Result<(), Code> {
    g.m.install_plugin(&ctx.plugin_file).map_err(|e| match e {
        Install::NoPlugin(_) => Code::NoPlugin,
        Install::Unsafe(_) => Code::UnsafeFolder,
        Install::Failed(_) => Code::Failed,
    })?;
    let dir = g.machine().plugin_dir().map_err(|_| Code::Failed)?;
    let path = format!(r"{dir}\{}", ctx.plugin_file);
    let shared = |g: &mut Guarded<'_>| -> Result<(), String> {
        for f in Flow::BOTH {
            for slot in Slot::BOTH {
                register(g, ctx.class(f, slot), f.name(slot), &path)?;
            }
        }
        g.create_key(flow.own_key(), None)?;
        g.create_key(flow.settings_key(), Some(Grant::SettingsForUsers))?;
        g.create_key(flow.status_key(), Some(Grant::StatusForAudio))?;
        g.create_key(flow.backup_key(), None)
    };
    shared(g).map_err(|_| Code::Failed)
}

/// Records the endpoint's state before the change, once (section 7.4), then
/// makes the change.
fn apply(g: &mut Guarded<'_>, e: &Endpoint, plan: &SlotPlan, switch: Option<u32>) -> Result<(), String> {
    let key = e.backup();
    g.create_key(&key, None)?;
    g.write(&key, "Format", &Value::dword(1))?;
    g.write(&key, "EndpointId", &Value::text(e.id()))?;
    let now = g.machine().now_ms() / 1000;
    g.write(&key, "Time", &Value::qword(now))?;
    g.write(&key, "Slot", &Value::dword(if plan.slot == Slot::Endpoint { 7 } else { 5 }))?;
    if let Some(s) = switch {
        g.write(&key, "EffectsSwitch", &Value::dword(s))?;
    }
    for (name, v) in &plan.before {
        g.write(&key, &format!("Before {name}"), &record(v.as_ref()))?;
    }
    for (name, v) in &plan.writes {
        g.write(&key, &format!("Wrote {name}"), &record(Some(v)))?;
    }
    for (name, value) in &plan.writes {
        g.write(&e.fx(), name, value)?;
    }
    Ok(())
}

/// Puts `before` back as value `name` of `fx` (or deletes it if there was none).
fn put_back(g: &mut Guarded<'_>, fx: &str, name: &str, before: Option<&Value>) -> Result<(), String> {
    match before {
        Some(v) => g.write(fx, name, v),
        None => g.delete_value(fx, name),
    }
}

/// Takes `flow`'s class ids out of value `name` of `fx`, as it is now: out of a
/// list, and an all-Candela classic value back to `before` (section 7.4, step 2).
fn take_out(g: &mut Guarded<'_>, ctx: &Ctx, flow: Flow, fx: &str, name: &str, now: &Value, before: Option<&Value>) -> Result<(), String> {
    if let Some(list) = now.as_multi() {
        if !list.iter().any(|s| ctx.is_candela(flow, s)) {
            return Ok(());
        }
        let rest: Vec<&String> = list.iter().filter(|s| !ctx.is_candela(flow, s)).collect();
        if rest.is_empty() && before.is_none() {
            return g.delete_value(fx, name);
        }
        return g.write(fx, name, &Value::multi(&rest));
    }
    if now.as_text().is_some_and(|t| ctx.is_candela(flow, &t)) {
        return put_back(g, fx, name, before);
    }
    Ok(())
}

/// Undoes Candela's change on the endpoint of `flow` with GUID `guid` from its
/// backup, then deletes the backup (section 7.4). A value that still holds
/// exactly what Candela wrote gets its old value back; one that changed since
/// keeps the change, without Candela's class id. A mode list Candela wrote stays
/// once another object joined its slot: it is that object's too now (section
/// 11). Nothing to do on an endpoint that is gone, or whose values no longer name
/// Candela at all: the driver rewrote them (section 7.8), and an old backup is
/// never written onto them. `fresh`: this job made the backup a moment ago, so
/// the values are Candela's own doing.
///
/// The values naming Candela go back last: the registry has no transactions,
/// and an undo stopped half-way must still leave a Candela class id behind, or
/// the next try would take the endpoint for one the driver rewrote and leave the
/// rest (a mode list) as Candela wrote it.
fn undo(g: &mut Guarded<'_>, ctx: &Ctx, flow: Flow, guid: &str, fresh: bool) -> Result<(), String> {
    let backup = backup_key(flow, guid);
    let kept = g.machine().values(&backup)?;
    let fx = fx_key(flow, guid);
    let here = g.machine().key_exists(&endpoint_key(flow, guid))? && g.machine().key_exists(&fx)?;
    if here && (fresh || ctx.named_in(flow, &g.machine().values(&fx)?)) {
        let mut wrote: Vec<(&str, Value)> = kept
            .iter()
            .filter_map(|(key, v)| {
                let name = key.strip_prefix("Wrote ")?;
                let Some(Some(value)) = unrecord(v) else {
                    return None;
                };
                writable(name).then_some((name, value))
            })
            .collect();
        wrote.sort_by_key(|(name, value)| (ctx.named_in(flow, &[(name.to_string(), value.clone())]), name.to_string()));
        for (name, value) in wrote {
            let before = find(&kept, &format!("Before {name}")).and_then(unrecord).flatten();
            match g.machine().read(&fx, name)? {
                Some(now) if now == value => {
                    let modes = part_of(name).is_some_and(|(_, p)| p == Part::Modes);
                    if modes && g.policy.slot_change(flow, name, &g.machine().values(&fx)?, before.as_ref()).is_err() {
                        continue;
                    }
                    put_back(g, &fx, name, before.as_ref())?
                }
                Some(now) => take_out(g, ctx, flow, &fx, name, &now, before.as_ref())?,
                None => {}
            }
        }
    }
    g.delete_tree(&backup)
}

/// Takes `flow`'s class ids out of an endpoint that has no backup of Candela's: a
/// list loses them; a classic value of Candela's goes.
fn sweep(g: &mut Guarded<'_>, ctx: &Ctx, flow: Flow, guid: &str) -> Result<(), String> {
    let fx = fx_key(flow, guid);
    for (name, now) in g.machine().values(&fx)? {
        if writable(&name) {
            take_out(g, ctx, flow, &fx, &name, &now, None)?;
        }
    }
    Ok(())
}

/// Puts the protected-mode value back as the button found it, if the button
/// recorded it and the value still holds the button's 1 (another program's
/// change since stays); then forgets the record.
fn restore_protected(g: &mut Guarded<'_>) -> Result<(), String> {
    let Some(rec) = g.machine().read(BACKUP_KEY, PROTECTED_RECORD)? else {
        return Ok(());
    };
    if let Some(before) = unrecord(&rec) {
        let now = g.machine().read(AUDIO_KEY, PROTECTED)?;
        if now == Some(Value::dword(1)) && before.as_ref() != Some(&Value::dword(1)) {
            g.policy.protected = true;
            let done = put_back(g, AUDIO_KEY, PROTECTED, before.as_ref());
            g.policy.protected = false;
            done?;
        }
    }
    g.delete_value(BACKUP_KEY, PROTECTED_RECORD)
}

/// The endpoints of `flow` Candela is on, by its backups.
fn backed_up(m: &dyn Machine, flow: Flow) -> Result<Vec<String>, String> {
    if !m.key_exists(flow.backup_key())? {
        return Ok(Vec::new());
    }
    Ok(m.subkeys(flow.backup_key())?.into_iter().filter(|k| is_guid(k)).map(|k| k.to_ascii_lowercase()).collect())
}

/// The endpoints of `flow` whose effect values name `flow`'s classes.
fn naming_candela(m: &dyn Machine, ctx: &Ctx, flow: Flow) -> Result<Vec<String>, String> {
    if !m.key_exists(devices(flow))? {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for k in m.subkeys(devices(flow))? {
        if is_guid(&k) && ctx.named_in(flow, &m.values(&fx_key(flow, &k))?) {
            found.push(k.to_ascii_lowercase());
        }
    }
    Ok(found)
}

/// Whether Candela is on any microphone or output.
fn in_use(m: &dyn Machine, ctx: &Ctx) -> Result<bool, String> {
    for flow in Flow::BOTH {
        if !backed_up(m, flow)?.is_empty() || !naming_candela(m, ctx, flow)?.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `HKLM\SOFTWARE\Candela` is there with nothing in it (a removal
/// stopped just before deleting it).
fn empty_candela_key(m: &dyn Machine) -> Result<bool, String> {
    Ok(m.key_exists(CANDELA_KEY)? && m.subkeys(CANDELA_KEY)?.is_empty() && m.values(CANDELA_KEY)?.is_empty())
}

/// Whether anything of Candela's shared parts is on the machine.
fn leftovers(m: &dyn Machine, ctx: &Ctx) -> Result<bool, String> {
    if m.key_exists(OWN_KEY)? || m.key_exists(RENDER_OWN_KEY)? || empty_candela_key(m)? {
        return Ok(true);
    }
    for c in ctx.classes.iter().flatten() {
        if m.key_exists(&class_key(c))? || m.key_exists(&list_key(c))? {
            return Ok(true);
        }
    }
    Ok(m.plugin_files().unwrap_or_default().iter().any(|f| f.starts_with(PLUGIN_PREFIX)))
}

/// After a job: Windows Audio restarted if an endpoint's values changed since
/// the last restart; and when no microphone and no output has Candela any more,
/// everything shared goes too (section 7.4, steps 3 and 4): the protected-mode
/// value back as the button found it, the class keys and engine-list entries,
/// Candela's keys, then (after the restart) the plugin's files. The record of
/// the protected-mode value stays (with the microphones' keys that hold it) until
/// the value is back, so that a removal stopped half-way puts it back next time.
fn finish(g: &mut Guarded<'_>, ctx: &Ctx) -> Result<(), String> {
    if in_use(g.machine(), ctx)? || !leftovers(g.machine(), ctx)? {
        if g.restart_owed {
            g.restart_audio()?;
        }
        return Ok(());
    }
    let mut problems = Vec::new();
    let restored = restore_protected(g);
    for c in ctx.classes.iter().flatten() {
        for key in [class_key(c), list_key(c)] {
            if let Err(e) = g.delete_tree(&key) {
                problems.push(e);
            }
        }
    }
    let own = restored
        .and_then(|()| g.delete_tree(OWN_KEY))
        .and_then(|()| g.delete_tree(RENDER_OWN_KEY))
        .and_then(|()| g.delete_candela_key_if_empty());
    if let Err(e) = own {
        problems.push(e);
    }
    if g.restart_owed
        && let Err(e) = g.restart_audio()
    {
        problems.push(e);
    }
    for f in g.machine().plugin_files().unwrap_or_default() {
        if f.starts_with(PLUGIN_PREFIX)
            && f.ends_with(".dll")
            && let Err(e) = g.m.delete_plugin(&f)
        {
            problems.push(e);
        }
    }
    let _ = g.m.remove_plugin_dir();
    if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) }
}

/// Deletes the plugin's files of other builds once the engine runs this one
/// (section 7.7); a file still in use goes at the next restart of Windows.
fn delete_old_plugins(g: &mut Guarded<'_>, ctx: &Ctx) {
    for f in g.machine().plugin_files().unwrap_or_default() {
        if f.starts_with(PLUGIN_PREFIX) && f.ends_with(".dll") && f != ctx.plugin_file {
            let _ = g.m.delete_plugin(&f);
        }
    }
}

/// Why nothing processed: blocked by protected audio if the engine never made
/// the plugin while the protected-mode value isn't 1 (section 3.4).
fn not_loaded(g: &Guarded<'_>, made: bool) -> Code {
    let unprotected = g.machine().read(AUDIO_KEY, PROTECTED).ok().flatten() == Some(Value::dword(1));
    if made || unprotected { Code::NotLoaded } else { Code::Blocked }
}

/// The slots the add job may try on an endpoint, the endpoint slot first, then
/// the stream slot (section 2.3; a combined Bluetooth output has only the stream
/// slot, render variant H); and whether Candela is on it already. The add job's
/// refusals that need no change to the machine come from here, so the button
/// gives them before it touches the protected-mode value.
fn slots_for(m: &dyn Machine, ctx: &Ctx, e: &Endpoint, found: &Found) -> Result<(Vec<Slot>, bool), Code> {
    let backup = m.key_exists(&e.backup()).map_err(|_| Code::Failed)?;
    let present = ctx.of(e.flow()).iter().any(|c| mentions(&found.values, c));
    if present && !backup {
        return Err(Code::NotUnderstood);
    }
    let slots: Vec<Slot> = Slot::BOTH
        .into_iter()
        .filter(|s| !(found.combined && *s == Slot::Endpoint))
        .filter(|s| present || plan_slot(&found.values, e.flow(), *s, ctx.class(e.flow(), *s)).is_ok())
        .collect();
    if slots.is_empty() {
        return Err(Code::NoUsableSlot);
    }
    Ok((slots, present))
}

/// What an output's check compares before and after (render section 7.5, step
/// 4): the mix format and the default outputs.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Scene {
    mix: Option<MixFormat>,
    defaults: Vec<String>,
}

impl Scene {
    fn of(m: &dyn Machine, e: &Endpoint) -> Scene {
        Scene { mix: m.mix_format(e), defaults: m.default_outputs() }
    }
}

/// Whether an output is as the add job left it once the plugin ran: the slot's
/// values exactly as written (the driver's and Windows' entries all there, in
/// their order, and Candela's where it was put), and the mix format and the
/// default outputs as before.
fn as_before(m: &dyn Machine, e: &Endpoint, plan: &SlotPlan, before: &Scene) -> bool {
    let Ok(now) = m.values(&e.fx()) else {
        return false;
    };
    let wrote = |name: &str| plan.writes.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
    let slot = plan.before.iter().all(|(name, was)| find(&now, name).cloned() == wrote(name).or_else(|| was.clone()));
    slot && Scene::of(m, e) == *before
}

/// The add job after its checks.
fn add_checked(g: &mut Guarded<'_>, ctx: &Ctx, e: &Endpoint, found: &Found, switch: Option<u32>) -> Code {
    let (slots, present) = match slots_for(g.machine(), ctx, e, found) {
        Ok(slots) => slots,
        Err(code) => return code,
    };
    // Set up before, and Candela's entries gone since: the driver rewrote the
    // key (section 7.8). The old backup goes, never written back.
    if !present && g.delete_tree(&e.backup()).is_err() {
        return Code::Failed;
    }
    if let Err(code) = install_shared(g, ctx, e.flow()) {
        return code;
    }
    if present {
        // Already on this endpoint (perhaps with an older plugin): registered
        // again above; restart and check.
        let verified = g.restart_and_verify(e);
        if verified == Ok(Verified::Loaded) {
            delete_old_plugins(g, ctx);
            return Code::Done;
        }
        let _ = undo(g, ctx, e.flow(), e.guid(), false);
        return match verified {
            Ok(Verified::SwitchedOff) => Code::SwitchedOff,
            Ok(Verified::NoStream) => Code::NotChecked,
            Ok(Verified::PlaybackFailed) => Code::PlaybackFailed,
            Ok(v) => not_loaded(g, v == Verified::Created),
            Err(_) => Code::Failed,
        };
    }
    let (mut made, mut broke) = (false, false);
    for slot in slots {
        // The values as they are now: an earlier slot's change is undone.
        let Ok(now) = g.machine().values(&e.fx()) else {
            return Code::Failed;
        };
        let Ok(plan) = plan_slot(&now, e.flow(), slot, ctx.class(e.flow(), slot)) else {
            continue;
        };
        let before = (e.flow() == Flow::Render).then(|| Scene::of(g.machine(), e));
        if apply(g, e, &plan, switch).is_err() {
            let _ = undo(g, ctx, e.flow(), e.guid(), true);
            return Code::Failed;
        }
        match g.restart_and_verify(e) {
            Ok(Verified::Loaded) => {
                if let Some(before) = &before
                    && !as_before(g.machine(), e, &plan, before)
                {
                    let _ = undo(g, ctx, e.flow(), e.guid(), true);
                    return Code::NotAsBefore;
                }
                delete_old_plugins(g, ctx);
                return Code::Done;
            }
            Ok(Verified::SwitchedOff) => {
                let _ = undo(g, ctx, e.flow(), e.guid(), true);
                return Code::SwitchedOff;
            }
            // The other slot can't be checked either.
            Ok(Verified::NoStream) => {
                let _ = undo(g, ctx, e.flow(), e.guid(), true);
                return Code::NotChecked;
            }
            Ok(v) => {
                made |= v == Verified::Created;
                broke |= v == Verified::PlaybackFailed;
                if undo(g, ctx, e.flow(), e.guid(), true).is_err() {
                    return Code::Failed;
                }
            }
            Err(_) => {
                let _ = undo(g, ctx, e.flow(), e.guid(), true);
                return Code::Failed;
            }
        }
    }
    if broke { Code::PlaybackFailed } else { not_loaded(g, made) }
}

/// **Add to a microphone or an output** (section 7.2): checks, the plugin and its
/// keys, the backup, the slot's values, a restart of Windows Audio and the check
/// that the plugin processes; the endpoint slot first, the stream slot if that
/// doesn't work. Undone at once when nothing works, with everything shared that
/// no endpoint uses.
pub fn add(m: &mut dyn Machine, ctx: &Ctx, e: &Endpoint) -> Code {
    let found = match check(m, ctx, e) {
        Ok(found) => found,
        Err(code) => return code,
    };
    let switch = m.effects_switch(e);
    let mut g = Guarded::new(m, Policy::new(ctx, &[(e.flow(), e.guid())]));
    let code = add_checked(&mut g, ctx, e, &found, switch);
    if code != Code::Done {
        let _ = finish(&mut g, ctx);
    }
    code
}

/// Whether the plugin can be added to `e`, read only (as the user may read):
/// the checks of [`add`] before it changes anything, and the slot it would try
/// first. Whether Windows then runs it there is only known once added (the
/// add job's own check, section 7.5).
pub fn can_add(m: &dyn Machine, ctx: &Ctx, e: &Endpoint) -> Result<Slot, Code> {
    let found = check(m, ctx, e)?;
    let (slots, _) = slots_for(m, ctx, e, &found)?;
    slots.first().copied().ok_or(Code::NoUsableSlot)
}

/// **Allow unsigned audio plugins** (the button, capture section 14 question 1):
/// records the protected-mode value as found (once, in the microphones' backup
/// key, for microphones and outputs alike), sets it to 1, then adds the plugin
/// to the endpoint. If that fails and no endpoint has Candela, the value goes
/// back at once.
pub fn allow_unsigned(m: &mut dyn Machine, ctx: &Ctx, e: &Endpoint) -> Code {
    let found = match check(m, ctx, e) {
        Ok(found) => found,
        Err(code) => return code,
    };
    if let Err(code) = slots_for(m, ctx, e, &found) {
        return code;
    }
    match m.key_exists(AUDIO_KEY) {
        Ok(true) => {}
        Ok(false) => return Code::NoAudioKey,
        Err(_) => return Code::Failed,
    }
    let mut g = Guarded::new(m, Policy::new(ctx, &[(e.flow(), e.guid())]));
    let set = (|| -> Result<(), String> {
        g.create_key(OWN_KEY, None)?;
        g.create_key(BACKUP_KEY, None)?;
        if g.machine().read(BACKUP_KEY, PROTECTED_RECORD)?.is_none() {
            let found = g.machine().read(AUDIO_KEY, PROTECTED)?;
            g.write(BACKUP_KEY, PROTECTED_RECORD, &record(found.as_ref()))?;
        }
        g.policy.protected = true;
        let set = g.write(AUDIO_KEY, PROTECTED, &Value::dword(1));
        g.policy.protected = false;
        set
    })();
    if set.is_err() {
        let _ = finish(&mut g, ctx);
        return Code::Failed;
    }
    add(m, ctx, e)
}

/// **Remove from a microphone or an output** (section 7.4): its values back from
/// the backup, its settings and status gone; with no endpoint left, everything
/// shared too.
pub fn remove(m: &mut dyn Machine, ctx: &Ctx, e: &Endpoint) -> Code {
    let mut g = Guarded::new(m, Policy::new(ctx, &[(e.flow(), e.guid())]));
    let done = (|| -> Result<(), String> {
        if g.machine().key_exists(&e.backup())? {
            undo(&mut g, ctx, e.flow(), e.guid(), false)?;
        } else {
            sweep(&mut g, ctx, e.flow(), e.guid())?;
        }
        for key in [e.flow().settings_key(), e.flow().status_key()] {
            if g.machine().key_exists(key)? {
                g.delete_value(key, e.guid())?;
            }
        }
        Ok(())
    })();
    let finished = finish(&mut g, ctx);
    if done.is_ok() && finished.is_ok() { Code::Done } else { Code::Failed }
}

/// **Renew** (Setup, after an update of Candela, with administrator rights):
/// when the plugin registered is older than this build's (`older`, by its
/// level), this build's takes its place on every microphone and output at once,
/// one file for all (section 7.7): its file and classes as the add job puts
/// them, Windows Audio restarted, and the check on the first device Candela is on
/// that is connected and can take it. No device's effect values change. If the
/// check fails, the classes name the old file again (it is still there) and
/// Windows Audio restarts once more: the devices go on with the old plugin, and
/// their pages offer to renew it. Done when there is nothing to renew.
pub fn renew(m: &mut dyn Machine, ctx: &Ctx, older: bool) -> Code {
    if !older {
        return Code::Done;
    }
    let mut first = None;
    for flow in Flow::BOTH {
        let Ok(guids) = backed_up(m, flow) else {
            return Code::Failed;
        };
        for guid in guids {
            let id = m.read(&backup_key(flow, &guid), "EndpointId").ok().flatten().and_then(|v| v.as_text());
            let e = id.and_then(|id| Endpoint::parse(&id)).filter(|e| e.flow() == flow && e.guid() == guid);
            if first.is_none() && e.as_ref().is_some_and(|e| check(m, ctx, e).is_ok()) {
                first = e;
            }
        }
    }
    let Some(e) = first else {
        return Code::NoEndpoint;
    };
    // What each class names now, to go back to.
    let before: Vec<(String, Option<Value>)> =
        ctx.classes.iter().flatten().map(|c| (c.clone(), m.read(&server_key(c), "").ok().flatten())).collect();
    let mut g = Guarded::new(m, Policy::new(ctx, &[]));
    let back = |g: &mut Guarded<'_>| {
        for (class, path) in &before {
            let _ = match path {
                Some(p) => g.write(&server_key(class), "", p),
                None => g.delete_tree(&class_key(class)).and_then(|()| g.delete_tree(&list_key(class))),
            };
        }
    };
    if let Err(code) = install_shared(&mut g, ctx, e.flow()) {
        back(&mut g);
        return code;
    }
    let verified = g.restart_and_verify(&e);
    if verified == Ok(Verified::Loaded) {
        delete_old_plugins(&mut g, ctx);
        return Code::Done;
    }
    back(&mut g);
    let _ = g.restart_audio();
    match verified {
        Ok(Verified::SwitchedOff) => Code::SwitchedOff,
        Ok(Verified::NoStream) => Code::NotChecked,
        Ok(Verified::PlaybackFailed) => Code::PlaybackFailed,
        Ok(v) => not_loaded(&g, v == Verified::Created),
        Err(_) => Code::Failed,
    }
}

/// **Remove everything** (Candela's uninstaller): every microphone and output
/// Candela is on (by its backups, and any other whose values still name
/// Candela's classes), then everything shared.
pub fn remove_all(m: &mut dyn Machine, ctx: &Ctx) -> Code {
    let mut backed: Vec<(Flow, String)> = Vec::new();
    let mut strays: Vec<(Flow, String)> = Vec::new();
    for flow in Flow::BOTH {
        let (Ok(mut guids), Ok(named)) = (backed_up(m, flow), naming_candela(m, ctx, flow)) else {
            return Code::Failed;
        };
        guids.sort();
        strays.extend(named.into_iter().filter(|g| !guids.contains(g)).map(|g| (flow, g)));
        backed.extend(guids.into_iter().map(|g| (flow, g)));
    }
    let all: Vec<(Flow, &str)> = backed.iter().chain(&strays).map(|(f, g)| (*f, g.as_str())).collect();
    let mut g = Guarded::new(m, Policy::new(ctx, &all));
    let mut ok = true;
    for (flow, guid) in &backed {
        ok &= undo(&mut g, ctx, *flow, guid, false).is_ok();
    }
    for (flow, guid) in &strays {
        ok &= sweep(&mut g, ctx, *flow, guid).is_ok();
    }
    ok &= finish(&mut g, ctx).is_ok();
    if ok { Code::Done } else { Code::Failed }
}

#[cfg(test)]
mod tests {
    use super::super::ids::{RENDER_BACKUP_KEY, RENDER_SETTINGS_KEY, RENDER_STATUS_KEY, SETTINGS_KEY, STATUS_KEY};
    use super::*;
    use std::collections::{BTreeMap, VecDeque};

    // The capture description's section 13 example ids.
    const ID: &str = "{0.0.1.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}";
    const GUID: &str = "{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}";
    const VENDOR: &str = "{7f3b2c10-5d4e-4a96-8b1c-9e0d2f4a6c83}";
    const VENDOR2: &str = "{2a9e4d61-0c3f-4b78-a5e2-6d1f8c0b3e97}";
    const OURS: &str = "{4c1a7d2e-9b05-4e83-a6f1-2d8c5b0e7f19}";
    const OURS_STREAM: &str = "{9d6b3f80-1e2a-4c57-b4d9-7a0c5e8f2b16}";
    const OTHER: &str = "{11111111-2222-3333-4444-555555555555}";
    const SECOND: &str = "{66666666-7777-8888-9999-000000000000}";
    const DIR: &str = r"C:\Program Files\Candela\apo";
    const FILE: &str = "candela_capture_apo_1_0_0.dll";
    // The render description's section 13 example ids.
    const OUT_ID: &str = "{0.0.0.00000000}.{8c4e2a71-3f5b-4d09-b6e8-1a7c9d0f3e52}";
    const OUT: &str = "{8c4e2a71-3f5b-4d09-b6e8-1a7c9d0f3e52}";
    const OUT_CLASS: &str = "{5d7e1f93-2c48-4b06-a1e9-7f3c0b8d4a26}";
    const OUT_STREAM: &str = "{a2c94e07-6b1d-4f38-9e52-d0b7f1c3a846}";
    const DRIVER: &str = "{3e9d1b64-7a20-4c85-9f3e-5b8a0c2d6e17}";
    const PARTNER: &str = "{6b2f8e09-1d4c-4a73-8e5b-0c9f7a3d2b41}";
    const CODEC: &str = "{d81a5c36-9e07-4f2b-a6c4-3e7b1f0d8a92}";
    const STREAM_OBJECT: &str = "{0f4c7b2e-58a1-4d96-b3e0-9a6d2c1f7e45}";
    const BLUETOOTH: &str = "{62dc1a93-ae24-464c-a43e-452f824c4250}";
    const BLUETOOTH_PAGE: &str = "{5860E1C5-F95C-4a7a-8EC8-8AEF24F379A1}";
    const MEDIA: &str = "{4780004e-7133-41d8-8c74-660dadd2c0ee}";
    const MOVIE: &str = "{b26feb0d-ec94-477c-9494-d1ab8e753f6e}";
    const EQ_PRE: &str = "{EACD2258-FCAC-4FF4-B36D-419E924A6D79}";
    const EQ_POST: &str = "{EC1CC9CE-FAED-4822-828A-82A81A6F018F}";
    // Made up for the tests.
    const OUT2: &str = "{77777777-8888-9999-aaaa-bbbbbbbbbbbb}";
    const ADD_ON: &str = "{abcdef01-2345-4678-9abc-def012345678}";
    const FORM_FACTOR: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},0";
    const SWITCH: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5";

    fn ctx() -> Ctx {
        Ctx { classes: [[OURS, OURS_STREAM], [OUT_CLASS, OUT_STREAM]].map(|f| f.map(String::from)), plugin_file: FILE.to_string() }
    }

    fn fx(pid: u32) -> String {
        format!("{FX},{pid}")
    }

    fn modes(pid: u32) -> String {
        format!("{MODES},{pid}")
    }

    #[derive(Clone, Debug, PartialEq)]
    struct Key {
        values: BTreeMap<String, (String, Value)>,
        grant: Option<Grant>,
    }

    /// A machine in memory. Keys by lower-case path. Every change is logged as
    /// `what|path|name`; change number `fail_at` fails.
    #[derive(Clone, Debug)]
    struct Mock {
        keys: BTreeMap<String, Key>,
        files: Vec<String>,
        plugin_ok: Result<(), Install>,
        in_use: bool,
        switch: Option<u32>,
        /// What each check finds, in turn; the last one stays.
        verified: VecDeque<Verified>,
        /// What changes on the machine while a check runs.
        during_verify: Option<fn(&mut Mock)>,
        mix: Option<MixFormat>,
        defaults: Vec<String>,
        restarts: usize,
        verifies: usize,
        changes: usize,
        fail_at: Option<usize>,
        log: Vec<String>,
        now: u64,
        build: Option<u32>,
    }

    impl Mock {
        fn new() -> Mock {
            Mock {
                keys: BTreeMap::new(),
                files: Vec::new(),
                plugin_ok: Ok(()),
                in_use: false,
                switch: Some(0),
                verified: VecDeque::from([Verified::Loaded]),
                during_verify: None,
                mix: Some(MixFormat { rate: 48_000, channels: 2, mask: 3 }),
                defaults: vec![OUT_ID.to_string(), OUT_ID.to_string()],
                restarts: 0,
                verifies: 0,
                changes: 0,
                fail_at: None,
                log: Vec::new(),
                now: 1_765_700_000_000,
                build: Some(19045),
            }
        }

        fn key(&mut self, path: &str) -> &mut Key {
            self.keys.entry(path.to_ascii_lowercase()).or_insert(Key { values: BTreeMap::new(), grant: None })
        }

        fn set(&mut self, path: &str, name: &str, v: Value) -> &mut Mock {
            self.key(path).values.insert(name.to_ascii_lowercase(), (name.to_string(), v));
            self
        }

        fn unset(&mut self, path: &str, name: &str) {
            self.key(path).values.remove(&name.to_ascii_lowercase());
        }

        fn get(&self, path: &str, name: &str) -> Option<Value> {
            self.keys.get(&path.to_ascii_lowercase())?.values.get(&name.to_ascii_lowercase()).map(|(_, v)| v.clone())
        }

        fn change(&mut self, what: String) -> Result<(), String> {
            self.changes += 1;
            if self.fail_at == Some(self.changes) {
                return Err(format!("failed on purpose: {what}"));
            }
            self.log.push(what);
            Ok(())
        }

        /// The registry and the files, to compare before and after.
        fn snapshot(&self) -> (BTreeMap<String, Key>, Vec<String>) {
            (self.keys.clone(), self.files.clone())
        }
    }

    impl Machine for Mock {
        fn key_exists(&self, path: &str) -> Result<bool, String> {
            Ok(self.keys.contains_key(&path.to_ascii_lowercase()))
        }

        fn subkeys(&self, path: &str) -> Result<Vec<String>, String> {
            let prefix = format!("{}\\", path.to_ascii_lowercase());
            Ok(self.keys.keys().filter_map(|k| k.strip_prefix(&prefix)).filter(|rest| !rest.contains('\\')).map(String::from).collect())
        }

        fn values(&self, path: &str) -> Result<Vec<(String, Value)>, String> {
            Ok(self.keys.get(&path.to_ascii_lowercase()).map(|k| k.values.values().cloned().collect()).unwrap_or_default())
        }

        fn read(&self, path: &str, name: &str) -> Result<Option<Value>, String> {
            Ok(self.get(path, name))
        }

        fn write(&mut self, path: &str, name: &str, value: &Value) -> Result<(), String> {
            if !self.key_exists(path)? {
                return Err(format!("no key {path}"));
            }
            self.change(format!("set|{path}|{name}"))?;
            self.set(path, name, value.clone());
            Ok(())
        }

        fn delete_value(&mut self, path: &str, name: &str) -> Result<(), String> {
            self.change(format!("unset|{path}|{name}"))?;
            if let Some(k) = self.keys.get_mut(&path.to_ascii_lowercase()) {
                k.values.remove(&name.to_ascii_lowercase());
            }
            Ok(())
        }

        fn create_key(&mut self, path: &str, grant: Option<Grant>) -> Result<(), String> {
            // Administrators can't make keys in the endpoints' tree (section 4.3).
            if under(path, r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices") && !self.key_exists(path)? {
                return Err("access denied".into());
            }
            self.change(format!("create|{path}|{grant:?}"))?;
            let mut at = String::new();
            for part in path.split('\\') {
                if !at.is_empty() {
                    at.push('\\');
                }
                at.push_str(part);
                self.key(&at);
            }
            if grant.is_some() {
                self.key(path).grant = grant;
            }
            Ok(())
        }

        fn delete_tree(&mut self, path: &str) -> Result<(), String> {
            self.change(format!("drop|{path}"))?;
            let p = path.to_ascii_lowercase();
            self.keys.retain(|k, _| *k != p && !k.starts_with(&format!("{p}\\")));
            Ok(())
        }

        fn plugin_dir(&self) -> Result<String, String> {
            Ok(DIR.to_string())
        }

        fn plugin_files(&self) -> Result<Vec<String>, String> {
            Ok(self.files.clone())
        }

        fn install_plugin(&mut self, file: &str) -> Result<(), Install> {
            self.plugin_ok.clone()?;
            self.change(format!("install|{file}")).map_err(Install::Failed)?;
            if !self.files.iter().any(|f| f == file) {
                self.files.push(file.to_string());
            }
            Ok(())
        }

        fn delete_plugin(&mut self, file: &str) -> Result<bool, String> {
            self.change(format!("unlink|{file}"))?;
            self.files.retain(|f| f != file);
            Ok(!self.in_use)
        }

        fn remove_plugin_dir(&mut self) -> Result<(), String> {
            Ok(())
        }

        fn effects_switch(&self, _: &Endpoint) -> Option<u32> {
            self.switch
        }

        fn restart_audio(&mut self) -> Result<(), String> {
            self.change("restart".into())?;
            self.restarts += 1;
            Ok(())
        }

        fn verify(&mut self, _: &Endpoint, _: u64) -> Verified {
            self.verifies += 1;
            if let Some(f) = self.during_verify {
                f(self);
            }
            if self.verified.len() > 1 {
                self.verified.pop_front().unwrap_or(Verified::NoStatus)
            } else {
                self.verified.front().copied().unwrap_or(Verified::NoStatus)
            }
        }

        fn windows_build(&self) -> Option<u32> {
            self.build
        }

        fn now_ms(&self) -> u64 {
            self.now
        }

        fn windows_dir(&self) -> Result<String, String> {
            Ok(r"C:\Windows".into())
        }

        fn mix_format(&self, _: &Endpoint) -> Option<MixFormat> {
            self.mix
        }

        fn default_outputs(&self) -> Vec<String> {
            self.defaults.clone()
        }
    }

    /// The capture description's section 13.1 microphone in `variant`, with a
    /// second microphone, a render endpoint, values Candela never touches and
    /// Windows' audio key.
    fn machine(variant: char) -> Mock {
        let mut m = Mock::new();
        let e = endpoint_key(Flow::Capture, GUID);
        m.set(&e, "DeviceState", Value::dword(1));
        m.set(&format!(r"{e}\Properties"), "{a45c254e-df1c-4efd-8020-67d146a850e0},2", Value::text("Microphone"));
        let f = fx_key(Flow::Capture, GUID);
        m.set(&f, &fx(1), Value::text(VENDOR2)).set(&f, &fx(4), Value::text("Vendor effects"));
        match variant {
            'A' => {
                m.keys.remove(&f.to_ascii_lowercase());
            }
            'B' => {}
            'C' => {
                m.set(&f, &fx(7), Value::text(VENDOR)).set(&f, &modes(7), Value::multi(&[DEFAULT_MODE]));
            }
            'D' => {
                m.set(&f, &fx(15), Value::multi(&[VENDOR, VENDOR2])).set(&f, &fx(7), Value::text(VENDOR));
                m.set(&f, &modes(7), Value::multi(&[DEFAULT_MODE]));
            }
            'E' => {
                m.key(&format!(r"{f}\{OTHER}"));
            }
            'F' => {
                m.set(&f, &fx(7), Value::text(VENDOR));
            }
            _ => unreachable!(),
        }
        m.set(&fx_key(Flow::Capture, SECOND), &fx(15), Value::multi(&[VENDOR]));
        m.set(&fx_key(Flow::Capture, SECOND), &modes(7), Value::multi(&[DEFAULT_MODE]));
        m.set(&endpoint_key(Flow::Capture, SECOND), "DeviceState", Value::dword(1));
        let render = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\{GUID}\FxProperties");
        m.set(&render, &fx(7), Value::text(VENDOR));
        // Keys every Windows has.
        let devices = r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices";
        for key in ["SOFTWARE", r"SOFTWARE\Classes", CLASSES, r"SOFTWARE\Classes\AudioEngine", APO_LIST, AUDIO_KEY, devices] {
            m.key(key);
        }
        for key in [format!(r"{devices}\Audio"), CAPTURE.to_string(), RENDER.to_string()] {
            m.key(&key);
        }
        m
    }

    /// A device format as render variant I reads it: an 8-byte header, then a
    /// wave format structure for 2 channels at 48000 Hz, extensible with `sub` if
    /// `tag` says so.
    fn device_format(tag: u16, sub: [u8; 16]) -> Value {
        let mut d = vec![0u8; 8];
        d.extend(tag.to_le_bytes());
        d.extend(2u16.to_le_bytes());
        d.extend(48_000u32.to_le_bytes());
        d.extend(384_000u32.to_le_bytes());
        d.extend(8u16.to_le_bytes());
        d.extend(32u16.to_le_bytes());
        if tag == 0xfffe {
            d.extend(22u16.to_le_bytes());
            d.extend(32u16.to_le_bytes());
            d.extend(3u32.to_le_bytes());
            d.extend(sub);
        } else {
            d.extend(0u16.to_le_bytes());
        }
        Value { kind: REG_BINARY, data: d }
    }

    fn expand(s: &str) -> Value {
        Value { kind: REG_EXPAND_SZ, data: Value::text(s).data }
    }

    /// The render description's section 13.1 output in `variant` (H: the
    /// combined Bluetooth headset of the same section), next to the capture
    /// fixture's microphones and a second output, with the driver's classes
    /// registered as drivers do: in the driver store, in `System32` through a
    /// variable, or not at all (the codec maker's).
    fn output(variant: char) -> Mock {
        let mut m = machine('B');
        let e = endpoint_key(Flow::Render, OUT);
        m.set(&e, "DeviceState", Value::dword(1));
        let p = format!(r"{e}\Properties");
        m.set(&p, FORM_FACTOR, Value::dword(if variant == 'H' { 5 } else { 1 }));
        m.set(&p, DEVICE_FORMAT, device_format(0xfffe, FLOAT_FORMAT));
        let f = fx_key(Flow::Render, OUT);
        m.key(&f);
        let d = |m: &mut Mock| {
            m.set(&f, &fx(15), Value::multi(&[PARTNER, CODEC])).set(&f, &modes(7), Value::multi(&[DEFAULT_MODE]));
            m.set(&f, &fx(13), Value::multi(&[STREAM_OBJECT])).set(&f, &modes(5), Value::multi(&[DEFAULT_MODE, MEDIA, MOVIE]));
        };
        match variant {
            'A' => {
                m.keys.remove(&f.to_ascii_lowercase());
            }
            'B' => {}
            'C' => {
                m.set(&f, &fx(7), Value::text(DRIVER)).set(&f, &modes(7), Value::multi(&[DEFAULT_MODE]));
            }
            'D' => d(&mut m),
            'E' => {
                m.key(&format!(r"{f}\{OTHER}"));
            }
            'F' => {
                m.set(&f, &fx(7), Value::text(DRIVER));
            }
            'G' => {
                d(&mut m);
                m.set(&f, &fx(5), Value::text(EQ_PRE)).set(&f, &fx(7), Value::text(EQ_POST));
            }
            'H' => {
                m.set(&p, COMBINED_BLUETOOTH, Value { kind: REG_BINARY, data: vec![0xff, 0xff] });
                m.set(&f, &fx(5), Value::text(BLUETOOTH)).set(&f, &fx(3), Value::text(BLUETOOTH_PAGE));
                m.set(&f, &modes(5), Value::multi(&[DEFAULT_MODE])).set(&f, &modes(6), Value::multi(&[DEFAULT_MODE]));
            }
            _ => unreachable!(),
        }
        m.set(&server_key(DRIVER), "", Value::text(r"C:\Windows\System32\DriverStore\FileRepository\vendor.inf_amd64_1a2b3c4d\vendorapo.dll"));
        m.set(&server_key(PARTNER), "", expand(r"%SystemRoot%\System32\partnerapo.dll"));
        m.set(&server_key(STREAM_OBJECT), "", Value::text(r"C:\WINDOWS\system32\streamapo.dll"));
        m.set(&endpoint_key(Flow::Render, OUT2), "DeviceState", Value::dword(1));
        let f2 = fx_key(Flow::Render, OUT2);
        m.set(&f2, &fx(15), Value::multi(&[PARTNER])).set(&f2, &modes(7), Value::multi(&[DEFAULT_MODE]));
        m
    }

    fn endpoint() -> Endpoint {
        Endpoint::parse(ID).unwrap()
    }

    fn second() -> Endpoint {
        Endpoint::parse(&format!("{}{SECOND}", Flow::Capture.prefix())).unwrap()
    }

    fn out() -> Endpoint {
        Endpoint::parse(OUT_ID).unwrap()
    }

    fn out2() -> Endpoint {
        Endpoint::parse(&format!("{{0.0.0.00000000}}.{OUT2}")).unwrap()
    }

    fn fx_values(m: &Mock) -> Option<Key> {
        m.keys.get(&fx_key(Flow::Capture, GUID).to_ascii_lowercase()).cloned()
    }

    fn out_values(m: &Mock) -> Option<Key> {
        m.keys.get(&fx_key(Flow::Render, OUT).to_ascii_lowercase()).cloned()
    }

    /// `m` is back exactly as `start` was: every key, value, grant and file.
    fn same(m: &Mock, start: &Mock) {
        let (now, then) = (m.snapshot(), start.snapshot());
        let mut differ: Vec<String> = Vec::new();
        for key in now.0.keys().chain(then.0.keys()) {
            if now.0.get(key) != then.0.get(key) && !differ.contains(key) {
                differ.push(key.clone());
            }
        }
        let show = |k: Option<&Key>| {
            k.map(|k| {
                k.values
                    .values()
                    .map(|(n, v)| match (v.as_text(), v.as_multi()) {
                        (Some(t), _) => format!("{n}={t}"),
                        (_, Some(l)) => format!("{n}={l:?}"),
                        _ => format!("{n}={:?}", v.data),
                    })
                    .collect::<Vec<_>>()
            })
        };
        for key in &differ {
            eprintln!("{key}:\n  now:  {:?}\n  then: {:?}", show(now.0.get(key)), show(then.0.get(key)));
        }
        assert!(differ.is_empty() && now.1 == then.1, "not back as it was (files {:?}, were {:?}): {:#?}", now.1, then.1, m.log);
    }

    fn added(variant: char) -> (Mock, Mock) {
        let start = machine(variant);
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done, "variant {variant}: {:?}", m.log);
        (start, m)
    }

    fn added_out(variant: char) -> (Mock, Mock) {
        let start = output(variant);
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &out()), Code::Done, "variant {variant}: {:?}", m.log);
        (start, m)
    }

    #[test]
    fn endpoints_are_microphones_or_outputs_and_nothing_else() {
        let e = endpoint();
        assert_eq!((e.flow(), e.guid(), e.id()), (Flow::Capture, GUID, ID));
        assert_eq!(e.fx(), format!(r"{CAPTURE}\{GUID}\FxProperties"));
        assert_eq!(e.backup(), format!(r"{BACKUP_KEY}\{GUID}"));
        assert_eq!(Endpoint::parse(&ID.to_ascii_uppercase()).map(|e| e.guid().to_string()), Some(GUID.to_string()));
        let o = out();
        assert_eq!((o.flow(), o.guid(), o.id()), (Flow::Render, OUT, OUT_ID));
        assert_eq!(
            o.fx(),
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\{8c4e2a71-3f5b-4d09-b6e8-1a7c9d0f3e52}\FxProperties"
        );
        assert_eq!(o.properties(), format!(r"{RENDER}\{OUT}\Properties"));
        assert_eq!(o.backup(), r"SOFTWARE\Candela\RenderEffects\Backup\{8c4e2a71-3f5b-4d09-b6e8-1a7c9d0f3e52}");
        for wrong in [
            "{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}",
            "{0.0.2.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}",
            "{1.0.0.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}",
            "{0.0.1.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f5}",
            "{0.0.1.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}\\..\\x",
            "{0.0.0.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}\\FxProperties",
            "{0.0.1.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f5g}",
            "{0.0.0.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58",
            "",
        ] {
            assert_eq!(Endpoint::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn values_are_stored_as_section_13_says() {
        // Variant C's new list: 79 UTF-16 units, 158 bytes.
        let v = Value::multi(&[VENDOR, OURS]);
        assert_eq!(v.data.len(), 158);
        let units: Vec<u16> = v.data.chunks(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
        let want: Vec<u16> = VENDOR.encode_utf16().chain([0]).chain(OURS.encode_utf16()).chain([0, 0]).collect();
        assert_eq!(units, want);
        assert_eq!(v.as_multi(), Some(vec![VENDOR.to_string(), OURS.to_string()]));
        assert_eq!(Value::text("Both").data, b"B\0o\0t\0h\0\0\0");
        assert_eq!(Value::dword(0xf).data, [15, 0, 0, 0]);
        for v in [None, Some(Value::multi(&[DEFAULT_MODE])), Some(Value { kind: 0x1234, data: vec![] })] {
            assert_eq!(unrecord(&record(v.as_ref())), Some(v));
        }
        assert_eq!(unrecord(&Value::dword(1)), None);
        assert_eq!(Code::ALL.iter().map(|c| Code::from_exit(*c as u32)).collect::<Vec<_>>(), Code::ALL.map(Some));
    }

    #[test]
    fn variant_b_gets_the_list_the_classic_value_and_the_mode_list() {
        let (_, m) = added('B');
        let f = fx_key(Flow::Capture, GUID);
        assert_eq!(m.get(&f, "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},15"), Some(Value::multi(&[OURS])));
        assert_eq!(m.get(&f, "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},7"), Some(Value::text(OURS)));
        assert_eq!(m.get(&f, "{d3993a3f-99c2-4402-b5ec-a92a0367664b},7"), Some(Value::multi(&[DEFAULT_MODE])));
        let b = backup_key(Flow::Capture, GUID);
        for name in [fx(7), fx(15), modes(7)] {
            assert_eq!(m.get(&b, &format!("Before {name}")), Some(record(None)), "{name} was absent");
        }
        assert_eq!(m.get(&b, &format!("Wrote {}", fx(15))), Some(record(Some(&Value::multi(&[OURS])))));
        assert_eq!(m.get(&b, "EndpointId"), Some(Value::text(ID)));
        assert_eq!(m.get(&b, "Slot"), Some(Value::dword(7)));
        assert_eq!(m.get(&b, "EffectsSwitch"), Some(Value::dword(0)));
        assert_eq!(m.get(&b, "Time"), Some(Value::qword(1_765_700_000)));
    }

    /// The owner's Elgato Wave:3 microphone on Windows 11 (capture section 2.4):
    /// no effect values of the driver's, only Windows' Voice Clarity effect pack
    /// linked, and the pack's settings stores as subkeys.
    fn effect_pack_machine() -> Mock {
        let mut m = machine('B');
        let f = fx_key(Flow::Capture, GUID);
        m.unset(&f, &fx(1));
        m.unset(&f, &fx(4));
        let pack = r"SWD\DRIVERENUM\{96bedf2c-18cb-4a15-b821-5e95ed0fea61}#VocaEffectPack&1&38cf50d&0";
        m.set(&f, EFFECT_PACK, Value::text(pack));
        let first = format!(r"{f}\{{4bfd7f96-d05b-487f-b02b-c7c8a1181f36}}");
        m.key(&first);
        for store in ["Default", "User", "Volatile"] {
            m.key(&format!(r"{first}\{store}"));
        }
        let second = format!(r"{f}\{{ec58d46d-db28-4fd3-bfc2-051c5a3738fc}}");
        m.key(&second);
        m.key(&format!(r"{second}\User"));
        let default = format!(r"{second}\Default");
        m.set(&default, "{c050f28d-e127-4336-8dc5-e65320c09dfe},1", Value::dword(0xffff_ffff));
        m.set(
            &default,
            "{c050f28d-e127-4336-8dc5-e65320c09dfe},2",
            Value::text("Reduces background noise to help your voice stand out more clearly by using AI"),
        );
        m
    }

    #[test]
    fn windows_effect_pack_stores_are_not_the_settings_framework_layout() {
        let start = effect_pack_machine();
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done, "{:?}", m.log);
        let f = fx_key(Flow::Capture, GUID);
        // Variant B in the endpoint slot, as on a microphone with no subkeys.
        assert_eq!(m.get(&f, &fx(15)), Some(Value::multi(&[OURS])));
        assert_eq!(m.get(&f, &fx(7)), Some(Value::text(OURS)));
        assert_eq!(m.get(&f, &modes(7)), Some(Value::multi(&[DEFAULT_MODE])));
        assert_eq!(m.get(&backup_key(Flow::Capture, GUID), "Slot"), Some(Value::dword(7)));
        // The effect pack's value and every store stay exactly as they were.
        assert_eq!(m.get(&f, EFFECT_PACK), start.get(&f, EFFECT_PACK));
        let below = format!("{}\\", f.to_ascii_lowercase());
        let stores = |m: &Mock| m.keys.iter().filter(|(k, _)| k.starts_with(&below)).map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>();
        assert_eq!(stores(&m), stores(&start));
        assert_eq!(stores(&start).len(), 7);
        assert!(m.log.iter().all(|l| !l.to_ascii_lowercase().contains(&below) && !l.contains(EFFECT_PACK)), "{:?}", m.log);
        let b = backup_key(Flow::Capture, GUID);
        assert!(m.values(&b).unwrap().iter().all(|(n, _)| !n.contains(EFFECT_PACK)), "nothing of the pack in the backup");
        assert!(effect_pack(&m.values(&f).unwrap()));
        // Undo gives back exactly what was there.
        assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
        same(&m, &start);
        // Windows not running the plugin: the existing refusal, undone.
        let mut m = start.clone();
        m.verified = VecDeque::from([Verified::Created]);
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::NotLoaded);
        same(&m, &start);
    }

    #[test]
    fn an_output_with_effect_pack_stores_is_told_apart_the_same_way() {
        let f = fx_key(Flow::Render, OUT);
        let context = format!(r"{f}\{{ec58d46d-db28-4fd3-bfc2-051c5a3738fc}}");
        let mut start = output('B');
        start.key(&context);
        start.set(&format!(r"{context}\Default"), "{c050f28d-e127-4336-8dc5-e65320c09dfe},1", Value::dword(1));
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &out()), Code::SettingsFramework, "stores without the effect pack's value");
        same(&m, &start);
        start.set(&f, EFFECT_PACK, Value::text(r"SWD\DRIVERENUM\{96bedf2c-18cb-4a15-b821-5e95ed0fea61}#Pack&1&0&0"));
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &out()), Code::Done, "{:?}", m.log);
        assert_eq!(m.get(&format!(r"{context}\Default"), "{c050f28d-e127-4336-8dc5-e65320c09dfe},1"), Some(Value::dword(1)));
        assert_eq!(remove(&mut m, &ctx(), &out()), Code::Done);
        same(&m, &start);
    }

    #[test]
    fn other_subkeys_are_still_the_settings_framework_layout() {
        let f = fx_key(Flow::Capture, GUID);
        let context = format!(r"{f}\{{ec58d46d-db28-4fd3-bfc2-051c5a3738fc}}");
        let with = |change: &dyn Fn(&mut Mock)| {
            let mut m = effect_pack_machine();
            change(&mut m);
            m
        };
        let cases: Vec<(&str, Mock)> = vec![
            ("an unknown subkey next to the stores", with(&|m| {
                m.key(&format!(r"{f}\{OTHER}"));
                m.key(&format!(r"{f}\{OTHER}\Settings"));
            })),
            ("a subkey not named by a GUID", with(&|m| {
                m.key(&format!(r"{f}\Default"));
            })),
            ("a context with no stores", with(&|m| {
                m.key(&format!(r"{f}\{OTHER}"));
            })),
            ("a context with values of its own", with(&|m| {
                m.set(&context, &fx(15), Value::multi(&[VENDOR]));
            })),
            ("a context with another subkey", with(&|m| {
                m.key(&format!(r"{context}\Driver"));
            })),
            ("a store with a subkey", with(&|m| {
                m.key(&format!(r"{context}\User\{OTHER}"));
            })),
            ("stores without the effect pack's value", with(&|m| m.unset(&f, EFFECT_PACK))),
            ("an empty effect pack value", with(&|m| {
                m.set(&f, EFFECT_PACK, Value::text(""));
            })),
            ("an effect pack value that isn't text", with(&|m| {
                m.set(&f, EFFECT_PACK, Value::dword(1));
            })),
        ];
        for (what, start) in cases {
            let mut m = start.clone();
            assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::SettingsFramework, "{what}");
            same(&m, &start);
            assert_eq!(m.restarts, 0, "{what}");
        }
    }

    #[test]
    fn variant_c_gets_a_list_with_the_vendors_object_first() {
        let (start, m) = added('C');
        let f = fx_key(Flow::Capture, GUID);
        assert_eq!(m.get(&f, &fx(15)), Some(Value::multi(&[VENDOR, OURS])));
        assert_eq!(m.get(&f, &fx(15)).unwrap().data.len(), 158);
        assert_eq!(m.get(&f, &fx(7)), start.get(&f, &fx(7)), "FX,7 unchanged");
        assert_eq!(m.get(&f, &modes(7)), start.get(&f, &modes(7)), "MODES,7 unchanged");
        let b = backup_key(Flow::Capture, GUID);
        assert_eq!(m.get(&b, &format!("Before {}", fx(7))), Some(record(Some(&Value::text(VENDOR)))));
        assert_eq!(m.get(&b, &format!("Before {}", fx(15))), Some(record(None)));
        assert_eq!(m.get(&b, &format!("Before {}", modes(7))), Some(record(Some(&Value::multi(&[DEFAULT_MODE])))));
        assert_eq!(m.get(&b, &format!("Wrote {}", fx(7))), None, "only what Candela wrote");
    }

    #[test]
    fn variant_d_gets_candela_appended() {
        let (start, m) = added('D');
        let f = fx_key(Flow::Capture, GUID);
        assert_eq!(m.get(&f, &fx(15)), Some(Value::multi(&[VENDOR, VENDOR2, OURS])));
        assert_eq!(m.get(&f, &fx(7)), start.get(&f, &fx(7)));
        assert_eq!(m.get(&f, &modes(7)), start.get(&f, &modes(7)));
        let b = backup_key(Flow::Capture, GUID);
        assert_eq!(m.get(&b, &format!("Before {}", fx(15))), Some(record(start.get(&f, &fx(15)).as_ref())));
    }

    #[test]
    fn variant_f_leaves_the_endpoint_slot_and_takes_the_stream_slot() {
        let (start, m) = added('F');
        let f = fx_key(Flow::Capture, GUID);
        assert_eq!(m.get(&f, &fx(7)), start.get(&f, &fx(7)));
        assert_eq!(m.get(&f, &fx(15)), None);
        assert_eq!(m.get(&f, &modes(7)), None, "never a mode list on a slot with objects");
        assert_eq!(m.get(&f, "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},13"), Some(Value::multi(&[OURS_STREAM])));
        assert_eq!(m.get(&f, "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},5"), Some(Value::text(OURS_STREAM)));
        assert_eq!(m.get(&f, "{d3993a3f-99c2-4402-b5ec-a92a0367664b},5"), Some(Value::multi(&[DEFAULT_MODE])));
        assert_eq!(m.get(&backup_key(Flow::Capture, GUID), "Slot"), Some(Value::dword(5)));
        // The stream slot by the same rules as the endpoint slot: C and D there.
        let mut m = machine('F');
        m.set(&f, &fx(5), Value::text(VENDOR2)).set(&f, &modes(5), Value::multi(&[DEFAULT_MODE]));
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(m.get(&f, &fx(13)), Some(Value::multi(&[VENDOR2, OURS_STREAM])));
        let mut m = machine('F');
        m.set(&f, &fx(13), Value::multi(&[VENDOR2])).set(&f, &modes(5), Value::multi(&[DEFAULT_MODE]));
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(m.get(&f, &fx(13)), Some(Value::multi(&[VENDOR2, OURS_STREAM])));
    }

    #[test]
    fn a_slot_that_cant_be_used_is_refused_without_a_trace() {
        let f = fx_key(Flow::Capture, GUID);
        // The stream slot holds the driver's objects without its mode list.
        let mut m = machine('F');
        m.set(&f, &fx(5), Value::text(VENDOR2));
        let start = m.clone();
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::NoUsableSlot);
        same(&m, &start);
        // Mode lists without the default mode: not understood, not used.
        let mut m = machine('B');
        m.set(&f, &modes(7), Value::multi(&["{9e90ea20-b493-4fd1-a1a8-7e1361a956cf}"]));
        m.set(&f, &modes(5), Value::multi(&["{9e90ea20-b493-4fd1-a1a8-7e1361a956cf}"]));
        let start = m.clone();
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::NoUsableSlot);
        same(&m, &start);
        // An all-zero entry is an empty slot; a mode list there is left as it is.
        let mut m = machine('B');
        m.set(&f, &fx(7), Value::text(NO_CLASS)).set(&f, &modes(7), Value::multi(&[DEFAULT_MODE]));
        let start = m.clone();
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(m.get(&f, &fx(7)), Some(Value::text(OURS)));
        assert_eq!(m.get(&backup_key(Flow::Capture, GUID), &format!("Wrote {}", modes(7))), None);
        assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
        same(&m, &start);
    }

    #[test]
    fn whether_the_plugin_can_be_added_is_read_without_changing_anything() {
        for (variant, want) in [
            ('A', Err(Code::NoEffectsKey)),
            ('B', Ok(Slot::Endpoint)),
            ('C', Ok(Slot::Endpoint)),
            ('D', Ok(Slot::Endpoint)),
            ('E', Err(Code::SettingsFramework)),
            ('F', Ok(Slot::Stream)),
        ] {
            let m = machine(variant);
            let start = m.snapshot();
            assert_eq!(can_add(&m, &ctx(), &endpoint()), want, "variant {variant}");
            assert_eq!(m.snapshot(), start);
            assert_eq!(m.changes, 0);
        }
        let mut off = machine('B');
        off.switch = Some(1);
        assert_eq!(can_add(&off, &ctx(), &endpoint()), Err(Code::EffectsOff));
    }

    #[test]
    fn refusals_change_nothing() {
        let with = |variant: char, change: &dyn Fn(&mut Mock)| {
            let mut m = machine(variant);
            change(&mut m);
            m
        };
        let f = fx_key(Flow::Capture, GUID);
        let cases: Vec<(Mock, Code)> = vec![
            (machine('A'), Code::NoEffectsKey),
            (machine('E'), Code::SettingsFramework),
            (
                with('C', &|m| {
                    m.set(&f, &fx(1), Value::text("{EACD2258-FCAC-4FF4-B36D-419E924A6D79}"));
                }),
                Code::EqualizerApo,
            ),
            (
                with('C', &|m| {
                    m.key(&format!(r"{EQUALIZER_APO_KEY}\{}", GUID.to_ascii_uppercase()));
                }),
                Code::EqualizerApo,
            ),
            (with('B', &|m| m.switch = Some(1)), Code::EffectsOff),
            (with('B', &|m| m.build = Some(16299)), Code::OldWindows),
            (
                with('B', &|m| {
                    m.set(&endpoint_key(Flow::Capture, GUID), "DeviceState", Value::dword(4));
                }),
                Code::NoEndpoint,
            ),
            (
                with('B', &|m| {
                    m.set(&endpoint_key(Flow::Capture, GUID), "DeviceState", Value::dword(0x1000_0002));
                }),
                Code::NoEndpoint,
            ),
            (with('B', &|m| m.keys.retain(|k, _| !k.contains("5e0c7a12"))), Code::NoEndpoint),
            (
                with('B', &|m| {
                    m.set(&f, &fx(15), Value::multi(&[OURS]));
                }),
                Code::NotUnderstood,
            ),
            // An output's class on a microphone.
            (
                with('C', &|m| {
                    m.set(&f, &fx(13), Value::multi(&[OUT_STREAM]));
                }),
                Code::NotUnderstood,
            ),
            (
                with('B', &|m| {
                    m.set(&f, &fx(15), Value::dword(3));
                    m.set(&f, &fx(13), Value::dword(3));
                }),
                Code::NoUsableSlot,
            ),
        ];
        for (start, code) in cases {
            let mut m = start.clone();
            assert_eq!(add(&mut m, &ctx(), &endpoint()), code);
            same(&m, &start);
            assert_eq!(m.restarts, 0);
            let mut m = start.clone();
            assert_eq!(allow_unsigned(&mut m, &ctx(), &endpoint()), code, "the button refuses alike");
            same(&m, &start);
            assert_eq!(m.restarts, 0);
        }
    }

    #[test]
    fn the_classes_are_registered_as_section_13_4_says() {
        let (_, m) = added('B');
        let class = format!(r"{CLASSES}\{OURS}");
        assert_eq!(class, r"SOFTWARE\Classes\CLSID\{4c1a7d2e-9b05-4e83-a6f1-2d8c5b0e7f19}");
        assert_eq!(m.get(&class, ""), Some(Value::text("Candela capture effects (endpoint)")));
        let server = format!(r"{class}\InprocServer32");
        let dll = Value::text(r"C:\Program Files\Candela\apo\candela_capture_apo_1_0_0.dll");
        assert_eq!(m.get(&server, ""), Some(dll.clone()));
        assert_eq!(m.get(&server, "ThreadingModel"), Some(Value::text("Both")));
        let list = format!(r"{APO_LIST}\{OURS}");
        assert_eq!(list, r"SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\{4c1a7d2e-9b05-4e83-a6f1-2d8c5b0e7f19}");
        assert_eq!(m.get(&list, "FriendlyName"), Some(Value::text("Candela capture effects (endpoint)")));
        assert_eq!(m.get(&list, "Copyright"), Some(Value::text(COPYRIGHT)));
        assert!(COPYRIGHT.chars().count() <= 255);
        // The outputs' classes too, the same way, to the same file (render section
        // 13.4): one registration, one update for both.
        for (class, name) in [
            (OURS, "Candela capture effects (endpoint)"),
            (OURS_STREAM, "Candela capture effects (stream)"),
            (OUT_CLASS, "Candela playback effects (endpoint)"),
            (OUT_STREAM, "Candela playback effects (stream)"),
        ] {
            let list = list_key(class);
            assert_eq!(m.get(&class_key(class), ""), Some(Value::text(name)));
            assert_eq!(m.get(&server_key(class), ""), Some(dll.clone()));
            assert_eq!(m.get(&server_key(class), "ThreadingModel"), Some(Value::text("Both")));
            assert_eq!(m.get(&list, "FriendlyName"), Some(Value::text(name)));
            for (value, n) in [
                ("MajorVersion", 1),
                ("MinorVersion", 0),
                ("Flags", 0xf),
                ("MinInputConnections", 1),
                ("MaxInputConnections", 1),
                ("MinOutputConnections", 1),
                ("MaxOutputConnections", 1),
                ("MaxInstances", 0xffff_ffff),
                ("NumAPOInterfaces", 1),
            ] {
                assert_eq!(m.get(&list, value), Some(Value::dword(n)), "{name}: {value}");
            }
            assert_eq!(m.get(&list, "APOInterface0"), Some(Value::text("{FD7F2B29-24D0-4B5C-B177-592C39F9CA10}")));
            assert_eq!(m.keys[&list.to_ascii_lowercase()].values.len(), 12, "nothing else");
        }
        assert_eq!(m.keys[&SETTINGS_KEY.to_ascii_lowercase()].grant, Some(Grant::SettingsForUsers));
        assert_eq!(m.keys[&STATUS_KEY.to_ascii_lowercase()].grant, Some(Grant::StatusForAudio));
        assert_eq!(m.keys[&BACKUP_KEY.to_ascii_lowercase()].grant, None, "administrators and SYSTEM only");
        assert!(!m.key_exists(RENDER_OWN_KEY).unwrap(), "the outputs' keys come with the first output");
        assert_eq!(m.files, [FILE]);
        assert_eq!((m.restarts, m.verifies), (1, 1));
        // An output's own keys, with the same grants (render section 4.8).
        let (_, m) = added_out('C');
        assert_eq!(m.keys[&RENDER_SETTINGS_KEY.to_ascii_lowercase()].grant, Some(Grant::SettingsForUsers));
        assert_eq!(m.keys[&RENDER_STATUS_KEY.to_ascii_lowercase()].grant, Some(Grant::StatusForAudio));
        assert_eq!(m.keys[&RENDER_BACKUP_KEY.to_ascii_lowercase()].grant, None);
        assert!(!m.key_exists(OWN_KEY).unwrap(), "no microphone's keys without a microphone");
        assert_eq!(m.get(&server_key(OUT_CLASS), ""), Some(dll));
    }

    #[test]
    fn adding_then_removing_gives_back_the_starting_state_exactly() {
        for variant in ['B', 'C', 'D', 'F'] {
            let (start, mut m) = added(variant);
            assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
            same(&m, &start);
            assert_eq!(m.restarts, 2, "variant {variant}: one restart to add, one to remove");
        }
    }

    #[test]
    fn the_protected_mode_value_goes_back_as_it_was_found() {
        for found in [None, Some(Value::dword(0)), Some(Value::dword(1))] {
            let mut start = machine('C');
            if let Some(v) = &found {
                start.set(AUDIO_KEY, PROTECTED, v.clone());
            }
            let mut m = start.clone();
            assert_eq!(allow_unsigned(&mut m, &ctx(), &endpoint()), Code::Done);
            assert_eq!(m.get(AUDIO_KEY, PROTECTED), Some(Value::dword(1)));
            assert_eq!(m.get(BACKUP_KEY, PROTECTED_RECORD), Some(record(found.as_ref())));
            assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
            assert_eq!(m.get(AUDIO_KEY, PROTECTED), found, "back as found");
            same(&m, &start);
        }
    }

    #[test]
    fn only_the_button_sets_the_protected_mode_value_and_a_later_change_stays() {
        let mut m = machine('B');
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(m.get(AUDIO_KEY, PROTECTED), None);
        assert!(m.log.iter().all(|l| !l.contains(PROTECTED)));
        // The button, then another program sets the value to 0 meanwhile: Candela
        // leaves that alone.
        let mut m = machine('B');
        assert_eq!(allow_unsigned(&mut m, &ctx(), &endpoint()), Code::Done);
        m.set(AUDIO_KEY, PROTECTED, Value::dword(0));
        assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(m.get(AUDIO_KEY, PROTECTED), Some(Value::dword(0)));
        // Pressed twice: the first record is the one put back.
        let mut m = machine('B');
        m.set(AUDIO_KEY, PROTECTED, Value::dword(0));
        let start = m.clone();
        assert_eq!(allow_unsigned(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(allow_unsigned(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(m.get(BACKUP_KEY, PROTECTED_RECORD), Some(record(Some(&Value::dword(0)))));
        assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
        same(&m, &start);
        // Kept while another microphone still has Candela.
        let mut m = machine('B');
        let start = m.clone();
        assert_eq!(allow_unsigned(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(add(&mut m, &ctx(), &second()), Code::Done);
        assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(m.get(AUDIO_KEY, PROTECTED), Some(Value::dword(1)));
        assert_eq!(remove(&mut m, &ctx(), &second()), Code::Done);
        same(&m, &start);
    }

    #[test]
    fn a_plugin_that_doesnt_process_is_taken_off_at_once() {
        use Verified::*;
        for (protected, verified, code, restarts) in [
            // Neither slot: two tries, then a restart without Candela.
            (None, vec![NoStatus], Code::Blocked, 3),
            (Some(Value::dword(0)), vec![NoStatus], Code::Blocked, 3),
            (Some(Value::dword(1)), vec![NoStatus], Code::NotLoaded, 3),
            // Made by the engine but never locked: not a signing matter.
            (None, vec![Created, NoStatus], Code::NotLoaded, 3),
            // Windows switched the microphone's effects off: no second try.
            (None, vec![SwitchedOff], Code::SwitchedOff, 2),
            // No stream to check with: not taken for protected audio, and no
            // second try (the other slot can't be checked either).
            (None, vec![NoStream], Code::NotChecked, 2),
        ] {
            let mut start = machine('D');
            if let Some(v) = &protected {
                start.set(AUDIO_KEY, PROTECTED, v.clone());
            }
            start.verified = verified.into();
            let mut m = start.clone();
            assert_eq!(add(&mut m, &ctx(), &endpoint()), code);
            same(&m, &start);
            assert_eq!(m.restarts, restarts, "{code:?}");
        }
        // After the button, the value goes back too when it still doesn't work.
        let mut start = machine('C');
        start.verified = [NoStatus].into();
        let mut m = start.clone();
        assert_eq!(allow_unsigned(&mut m, &ctx(), &endpoint()), Code::NotLoaded);
        same(&m, &start);
    }

    #[test]
    fn the_stream_slot_is_tried_when_the_endpoint_slot_doesnt_process() {
        let mut start = machine('C');
        start.verified = [Verified::NoStatus, Verified::Loaded].into();
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done);
        let f = fx_key(Flow::Capture, GUID);
        assert_eq!(m.get(&f, &fx(15)), None, "the endpoint slot as it was");
        assert_eq!(m.get(&f, &fx(13)), Some(Value::multi(&[OURS_STREAM])));
        assert_eq!(m.get(&f, &fx(5)), Some(Value::text(OURS_STREAM)));
        assert_eq!(m.get(&f, &modes(5)), Some(Value::multi(&[DEFAULT_MODE])));
        let b = backup_key(Flow::Capture, GUID);
        assert_eq!(m.get(&b, "Slot"), Some(Value::dword(5)));
        assert_eq!(m.get(&b, &format!("Wrote {}", fx(15))), None, "the first try's record is gone");
        assert_eq!(m.restarts, 2);
        assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
        same(&m, &start);
    }

    #[test]
    fn a_failure_half_way_leaves_the_microphone_as_it_was() {
        for variant in ['B', 'C', 'D', 'F'] {
            let start = machine(variant);
            let mut probe = start.clone();
            assert_eq!(add(&mut probe, &ctx(), &endpoint()), Code::Done);
            for n in 1..=probe.changes {
                let mut m = start.clone();
                m.fail_at = Some(n);
                let code = add(&mut m, &ctx(), &endpoint());
                assert_ne!(code, Code::Done, "variant {variant}, change {n}");
                assert_eq!(fx_values(&m), fx_values(&start), "variant {variant}, change {n} failed ({code:?}): {:?}", m.log);
                assert!(!m.key_exists(&backup_key(Flow::Capture, GUID)).unwrap(), "no backup left for an undone add");
            }
            // Removing has no way back half-way (the registry has no
            // transactions), but its record stays until it is done: removing
            // again finishes it, exactly.
            let (_, added) = added(variant);
            let mut probe = added.clone();
            probe.changes = 0;
            assert_eq!(remove(&mut probe, &ctx(), &endpoint()), Code::Done);
            for n in 1..=probe.changes {
                let mut m = added.clone();
                m.changes = 0;
                m.fail_at = Some(n);
                let first = remove(&mut m, &ctx(), &endpoint());
                m.fail_at = None;
                assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done, "variant {variant}, change {n} ({first:?})");
                same(&m, &start);
            }
        }
    }

    #[test]
    fn the_shared_parts_stay_while_another_microphone_uses_them() {
        let start = machine('C');
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(add(&mut m, &ctx(), &second()), Code::Done);
        assert_eq!(m.get(&second().fx(), &fx(15)), Some(Value::multi(&[VENDOR, OURS])));
        assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
        assert!(m.key_exists(&format!(r"{CLASSES}\{OURS}")).unwrap());
        assert_eq!(m.files, [FILE]);
        assert_eq!(fx_values(&m), fx_values(&start));
        assert_eq!(remove(&mut m, &ctx(), &second()), Code::Done);
        same(&m, &start);
    }

    #[test]
    fn values_changed_since_keep_the_change_without_candela() {
        let f = fx_key(Flow::Capture, GUID);
        // A driver tool adds an object after Candela's.
        let (start, mut m) = added('D');
        m.set(&f, &fx(15), Value::multi(&[VENDOR, VENDOR2, OURS, OTHER]));
        assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(m.get(&f, &fx(15)), Some(Value::multi(&[VENDOR, VENDOR2, OTHER])));
        assert_eq!(m.get(&f, &fx(7)), start.get(&f, &fx(7)));
        // Variant B with a list changed since: the all-Candela classic value goes
        // back from the backup (absent). The mode list Candela wrote stays: the
        // other object in the slot runs by it now, and a mode list of a slot with
        // other objects is never changed (section 11).
        let (start, mut m) = added('B');
        m.set(&f, &fx(15), Value::multi(&[OTHER, OURS]));
        assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(m.get(&f, &fx(15)), Some(Value::multi(&[OTHER])));
        assert_eq!(m.get(&f, &fx(7)), start.get(&f, &fx(7)));
        assert_eq!(m.get(&f, &modes(7)), Some(Value::multi(&[DEFAULT_MODE])));
        assert!(!m.key_exists(&backup_key(Flow::Capture, GUID)).unwrap());
    }

    #[test]
    fn after_a_driver_update_the_old_backup_is_never_written_back() {
        let f = fx_key(Flow::Capture, GUID);
        // The driver's INF rewrote the effects key: Candela's entries are gone,
        // and the new values hold the mode list Candela once wrote in variant B.
        let rewritten = {
            let mut r = machine('C');
            r.set(&f, &fx(7), Value::text(VENDOR2));
            r.keys[&f.to_ascii_lowercase()].clone()
        };
        for variant in ['B', 'C'] {
            let (_, mut m) = added(variant);
            m.keys.insert(f.to_ascii_lowercase(), rewritten.clone());
            let log = m.log.len();
            assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
            assert_eq!(fx_values(&m), Some(rewritten.clone()), "variant {variant}: the driver's new values stay");
            assert!(m.log[log..].iter().all(|l| !l.contains("MMDevices")), "{:?}", &m.log[log..]);
            // Added again: a fresh backup of the new values.
            let (_, mut m) = added(variant);
            m.keys.insert(f.to_ascii_lowercase(), rewritten.clone());
            assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done);
            assert_eq!(m.get(&f, &fx(15)), Some(Value::multi(&[VENDOR2, OURS])));
            let b = backup_key(Flow::Capture, GUID);
            assert_eq!(m.get(&b, &format!("Before {}", fx(7))), Some(record(Some(&Value::text(VENDOR2)))));
            assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
            assert_eq!(fx_values(&m), Some(rewritten.clone()));
        }
    }

    #[test]
    fn a_microphone_gone_meanwhile_only_loses_its_backup() {
        let (_, mut m) = added('C');
        m.keys.retain(|k, _| !k.starts_with(&endpoint_key(Flow::Capture, GUID).to_ascii_lowercase()));
        let log = m.log.len();
        assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
        assert!(m.log[log..].iter().all(|l| !l.contains("MMDevices")), "{:?}", &m.log[log..]);
        assert!(!m.key_exists(OWN_KEY).unwrap());
        assert!(m.files.is_empty());
    }

    #[test]
    fn removing_everything_restores_every_microphone() {
        let mut start = machine('B');
        start.set(AUDIO_KEY, PROTECTED, Value::dword(0));
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(allow_unsigned(&mut m, &ctx(), &second()), Code::Done);
        m.in_use = true;
        assert_eq!(remove_all(&mut m, &ctx()), Code::Done);
        same(&m, &start);
        // A microphone naming Candela without a backup loses Candela's id too.
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done);
        m.set(&second().fx(), &fx(15), Value::multi(&[VENDOR, OURS]));
        assert_eq!(remove_all(&mut m, &ctx()), Code::Done);
        same(&m, &start);
        // Nothing of Candela's there: nothing changes, no restart.
        let mut m = start.clone();
        assert_eq!(remove_all(&mut m, &ctx()), Code::Done);
        assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!((m.restarts, m.log.len()), (0, 0));
    }

    #[test]
    fn an_update_installs_the_new_file_and_deletes_the_old_one() {
        let (start, mut m) = added('C');
        let newer = Ctx { plugin_file: "candela_capture_apo_1_0_1.dll".into(), ..ctx() };
        assert_eq!(add(&mut m, &newer, &endpoint()), Code::Done);
        assert_eq!(m.files, ["candela_capture_apo_1_0_1.dll"]);
        let dll = Value::text(r"C:\Program Files\Candela\apo\candela_capture_apo_1_0_1.dll");
        for class in [OURS, OURS_STREAM, OUT_CLASS, OUT_STREAM] {
            assert_eq!(m.get(&server_key(class), ""), Some(dll.clone()), "every class moves to the new file");
        }
        assert_eq!(m.get(&fx_key(Flow::Capture, GUID), &fx(15)), Some(Value::multi(&[VENDOR, OURS])), "the microphone's values once");
        assert_eq!(remove(&mut m, &newer, &endpoint()), Code::Done);
        same(&m, &start);
    }

    #[test]
    fn a_renewal_moves_every_device_to_the_new_file_and_leaves_their_values() {
        let (_, mut m) = added('C');
        let values = fx_values(&m);
        let newer = Ctx { plugin_file: "candela_capture_apo_1_0_1.dll".into(), ..ctx() };
        // Not older: nothing at all.
        let start = m.clone();
        assert_eq!(renew(&mut m, &newer, false), Code::Done);
        same(&m, &start);
        assert_eq!(m.restarts, start.restarts);
        assert_eq!(renew(&mut m, &newer, true), Code::Done, "{:?}", m.log);
        assert_eq!(m.files, ["candela_capture_apo_1_0_1.dll"]);
        let dll = Value::text(r"C:\Program Files\Candela\apo\candela_capture_apo_1_0_1.dll");
        for class in [OURS, OURS_STREAM, OUT_CLASS, OUT_STREAM] {
            assert_eq!(m.get(&server_key(class), ""), Some(dll.clone()), "every class moves to the new file");
        }
        assert_eq!(fx_values(&m), values, "the microphone's values stay as they are");
        assert_eq!((m.restarts, m.verifies), (start.restarts + 1, start.verifies + 1));
    }

    #[test]
    fn a_renewal_that_doesnt_run_goes_back_to_the_old_file() {
        let (_, mut m) = added('C');
        let values = fx_values(&m);
        let old = m.get(&server_key(OURS), "");
        let newer = Ctx { plugin_file: "candela_capture_apo_1_0_1.dll".into(), ..ctx() };
        m.verified = [Verified::Created].into();
        let restarts = m.restarts;
        assert_eq!(renew(&mut m, &newer, true), Code::NotLoaded);
        for class in [OURS, OURS_STREAM, OUT_CLASS, OUT_STREAM] {
            assert_eq!(m.get(&server_key(class), ""), old, "the old file again");
        }
        assert!(m.files.contains(&FILE.to_string()), "the old file stays");
        assert_eq!(fx_values(&m), values);
        assert!(m.keys.contains_key(&backup_key(Flow::Capture, GUID).to_ascii_lowercase()), "still on the microphone");
        assert_eq!(m.restarts, restarts + 2, "Windows Audio runs the old file again");
        // No device connected to check it on: nothing changes.
        let (_, mut m) = added('C');
        m.set(&endpoint_key(Flow::Capture, GUID), "DeviceState", Value::dword(4));
        let start = m.clone();
        assert_eq!(renew(&mut m, &newer, true), Code::NoEndpoint);
        same(&m, &start);
    }

    #[test]
    fn a_missing_plugin_or_an_unsafe_folder_is_refused_without_a_trace() {
        for (plugin, code) in [
            (Err(Install::NoPlugin("missing".into())), Code::NoPlugin),
            (Err(Install::Unsafe(r"C:\Program Files\Candela".into())), Code::UnsafeFolder),
            (Err(Install::Failed("disk full".into())), Code::Failed),
        ] {
            for (mut start, e) in [(machine('C'), endpoint()), (output('C'), out())] {
                start.plugin_ok = plugin.clone();
                let mut m = start.clone();
                assert_eq!(add(&mut m, &ctx(), &e), code);
                same(&m, &start);
                let mut m = start.clone();
                assert_eq!(allow_unsigned(&mut m, &ctx(), &e), code);
                same(&m, &start);
            }
        }
    }

    #[test]
    fn the_guard_refuses_everything_the_description_forbids() {
        let start = machine('C');
        let mut m = start.clone();
        let c = ctx();
        let mut g = Guarded::new(&mut m, Policy::new(&c, &[(Flow::Capture, GUID)]));
        let render = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\{GUID}\FxProperties");
        let f = fx_key(Flow::Capture, GUID);
        let props = format!(r"{}\Properties", endpoint_key(Flow::Capture, GUID));
        let refused_values = [
            (render.clone(), fx(7)),
            (fx_key(Flow::Capture, SECOND), fx(15)),
            (f.clone(), fx(1)),
            (f.clone(), fx(2)),
            (f.clone(), fx(6)),
            (f.clone(), fx(14)),
            (f.clone(), modes(6)),
            // The per-device switch, wherever it is said to live.
            (f.clone(), SWITCH.to_string()),
            (props.clone(), SWITCH.to_string()),
            (endpoint_key(Flow::Capture, GUID), "DeviceState".to_string()),
            (AUDIO_KEY.to_string(), PROTECTED.to_string()),
            (AUDIO_KEY.to_string(), "Other".to_string()),
            (EQUALIZER_APO_KEY.to_string(), GUID.to_string()),
            (format!(r"{CLASSES}\{VENDOR}"), String::new()),
            (format!(r"{CLASSES}\{VENDOR}\InprocServer32"), String::new()),
            (format!(r"{APO_LIST}\{VENDOR}"), "Flags".to_string()),
            (format!(r"{CLASSES}\{OURS}"), "Anything".to_string()),
            (format!(r"{APO_LIST}\{OURS}"), "APOInterface1".to_string()),
            (r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies".to_string(), "x".to_string()),
            (r"SOFTWARE\CandelaX".to_string(), "x".to_string()),
            (CANDELA_KEY.to_string(), "x".to_string()),
        ];
        for (path, name) in &refused_values {
            assert!(g.write(path, name, &Value::dword(1)).is_err(), "write {path} {name}");
            assert!(g.delete_value(path, name).is_err(), "delete {path} {name}");
        }
        // The vendor's objects stay, in their order, with Candela after them; the
        // mode list of a slot with the vendor's object in it stays as it is.
        for (name, v) in [
            (fx(7), Value::text(OURS)),
            (fx(7), Value::text(NO_CLASS)),
            (fx(15), Value::multi(&[OURS])),
            (fx(15), Value::multi(&[OURS, VENDOR])),
            (fx(15), Value::multi(&[VENDOR, OTHER, OURS])),
            (modes(7), Value::multi(&[DEFAULT_MODE, OTHER])),
        ] {
            assert!(g.write(&f, &name, &v).is_err(), "{name} = {:?}", v.as_multi().or(v.as_text().map(|t| vec![t])));
        }
        for name in [fx(7), modes(7)] {
            assert!(g.delete_value(&f, &name).is_err(), "delete {name}");
        }
        for key in [
            f.clone(),
            format!(r"{f}\{OTHER}"),
            endpoint_key(Flow::Capture, GUID),
            props,
            CAPTURE.to_string(),
            render,
            format!(r"{CLASSES}\{VENDOR}"),
            CLASSES.to_string(),
            APO_LIST.to_string(),
            AUDIO_KEY.to_string(),
            r"SOFTWARE\Microsoft".to_string(),
            CANDELA_KEY.to_string(),
        ] {
            assert!(g.create_key(&key, None).is_err(), "create {key}");
            assert!(g.delete_tree(&key).is_err(), "delete {key}");
        }
        // The two grants, on their own keys only.
        assert!(g.create_key(BACKUP_KEY, Some(Grant::SettingsForUsers)).is_err());
        assert!(g.create_key(STATUS_KEY, Some(Grant::SettingsForUsers)).is_err());
        assert!(g.create_key(SETTINGS_KEY, Some(Grant::StatusForAudio)).is_err());
        assert!(g.create_key(OWN_KEY, Some(Grant::SettingsForUsers)).is_err());
        assert!(g.create_key(RENDER_STATUS_KEY, Some(Grant::SettingsForUsers)).is_err());
        assert!(g.create_key(&f, Some(Grant::SettingsForUsers)).is_err());
        drop(g);
        same(&m, &start);
        // What it allows.
        let mut g = Guarded::new(&mut m, Policy::new(&c, &[(Flow::Capture, GUID)]));
        assert!(g.write(&f, &fx(15).to_ascii_uppercase(), &Value::multi(&[VENDOR, OURS])).is_ok());
        assert!(g.create_key(SETTINGS_KEY, Some(Grant::SettingsForUsers)).is_ok());
        assert!(g.create_key(RENDER_SETTINGS_KEY, Some(Grant::SettingsForUsers)).is_ok());
    }

    /// What a log line may touch: the chosen endpoints' six values, Candela's
    /// own keys, its class keys, the protected-mode value, the plugin's files and
    /// Windows Audio.
    fn allowed(line: &str, endpoints: &[(Flow, &str)]) -> bool {
        let class = |p: &str| {
            [OURS, OURS_STREAM, OUT_CLASS, OUT_STREAM]
                .iter()
                .any(|c| [class_key(c), server_key(c), list_key(c)].iter().any(|k| k.eq_ignore_ascii_case(p)))
        };
        let fx = |p: &str| endpoints.iter().any(|(f, g)| fx_key(*f, g).eq_ignore_ascii_case(p));
        let parts: Vec<&str> = line.split('|').collect();
        match parts.as_slice() {
            ["set" | "unset", path, name] => {
                (fx(path) && writable(name))
                    || own(path)
                    || class(path)
                    || (path.eq_ignore_ascii_case(AUDIO_KEY) && name.eq_ignore_ascii_case(PROTECTED))
            }
            ["create", path, grant] => {
                (own(path) || class(path))
                    && match *grant {
                        "None" => true,
                        "Some(SettingsForUsers)" => {
                            path.eq_ignore_ascii_case(SETTINGS_KEY) || path.eq_ignore_ascii_case(RENDER_SETTINGS_KEY)
                        }
                        "Some(StatusForAudio)" => path.eq_ignore_ascii_case(STATUS_KEY) || path.eq_ignore_ascii_case(RENDER_STATUS_KEY),
                        _ => false,
                    }
            }
            ["drop", path] => own(path) || class(path) || path.eq_ignore_ascii_case(CANDELA_KEY),
            ["install" | "unlink", file] => file.starts_with(PLUGIN_PREFIX),
            ["restart"] => true,
            _ => false,
        }
    }

    #[test]
    fn every_job_keeps_to_the_allowed_places() {
        for variant in ['B', 'C', 'D', 'F'] {
            for verified in [Verified::Loaded, Verified::NoStatus] {
                let mut m = machine(variant);
                m.verified = [verified].into();
                add(&mut m, &ctx(), &endpoint());
                allow_unsigned(&mut m, &ctx(), &endpoint());
                add(&mut m, &ctx(), &second());
                remove(&mut m, &ctx(), &endpoint());
                add(&mut m, &ctx(), &endpoint());
                let newer = Ctx { plugin_file: format!("{PLUGIN_PREFIX}9.dll"), ..ctx() };
                renew(&mut m, &newer, true);
                remove_all(&mut m, &ctx());
                assert!(!m.log.is_empty());
                for line in &m.log {
                    assert!(allowed(line, &[(Flow::Capture, GUID), (Flow::Capture, SECOND)]), "variant {variant}: {line}");
                    assert!(!line.to_ascii_lowercase().contains(&RENDER.to_ascii_lowercase()), "{line}");
                }
                // The other microphone's values only by its own jobs.
                let mut m = machine(variant);
                m.verified = [verified].into();
                add(&mut m, &ctx(), &endpoint());
                remove(&mut m, &ctx(), &endpoint());
                for line in &m.log {
                    assert!(allowed(line, &[(Flow::Capture, GUID)]), "variant {variant}: {line}");
                }
            }
        }
    }

    // Outputs (docs/protocols/windows-render-apo.md).

    #[test]
    fn an_output_gets_the_values_of_section_13_2() {
        let f = fx_key(Flow::Render, OUT);
        let b = backup_key(Flow::Render, OUT);
        // B: the list, the classic value and the mode list, all three absent before.
        let (_, m) = added_out('B');
        assert_eq!(m.get(&f, "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},15"), Some(Value::multi(&["{5d7e1f93-2c48-4b06-a1e9-7f3c0b8d4a26}"])));
        assert_eq!(m.get(&f, "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},7"), Some(Value::text("{5d7e1f93-2c48-4b06-a1e9-7f3c0b8d4a26}")));
        assert_eq!(m.get(&f, "{d3993a3f-99c2-4402-b5ec-a92a0367664b},7"), Some(Value::multi(&["{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}"])));
        for name in [fx(7), fx(15), modes(7)] {
            assert_eq!(m.get(&b, &format!("Before {name}")), Some(record(None)), "{name} was absent");
        }
        assert_eq!(m.get(&b, "EndpointId"), Some(Value::text(OUT_ID)));
        assert_eq!(m.get(&b, "Slot"), Some(Value::dword(7)));
        assert_eq!(m.get(&f, &fx(13)), None, "the stream slot untouched");
        // C: Candela first, the driver's object after it: 79 units, 158 bytes.
        let (start, m) = added_out('C');
        let list = m.get(&f, &fx(15)).unwrap();
        assert_eq!(list, Value::multi(&["{5d7e1f93-2c48-4b06-a1e9-7f3c0b8d4a26}", "{3e9d1b64-7a20-4c85-9f3e-5b8a0c2d6e17}"]));
        assert_eq!(list.data.len(), 158);
        let units: Vec<u16> = list.data.chunks(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
        let want: Vec<u16> = OUT_CLASS.encode_utf16().chain([0]).chain(DRIVER.encode_utf16()).chain([0, 0]).collect();
        assert_eq!(units, want);
        assert_eq!(m.get(&f, &fx(7)), start.get(&f, &fx(7)), "FX,7 unchanged");
        assert_eq!(m.get(&f, &modes(7)), start.get(&f, &modes(7)), "MODES,7 unchanged");
        assert_eq!(m.get(&b, &format!("Before {}", fx(7))), Some(record(Some(&Value::text(DRIVER)))));
        assert_eq!(m.get(&b, &format!("Before {}", fx(15))), Some(record(None)));
        assert_eq!(m.get(&b, &format!("Before {}", modes(7))), Some(record(Some(&Value::multi(&[DEFAULT_MODE])))));
        // D: Candela before the partner's and the codec maker's objects: 118
        // units, 236 bytes; nothing else changes, the stream slot least of all.
        let (start, m) = added_out('D');
        let list = m.get(&f, &fx(15)).unwrap();
        assert_eq!(
            list,
            Value::multi(&[
                "{5d7e1f93-2c48-4b06-a1e9-7f3c0b8d4a26}",
                "{6b2f8e09-1d4c-4a73-8e5b-0c9f7a3d2b41}",
                "{d81a5c36-9e07-4f2b-a6c4-3e7b1f0d8a92}"
            ])
        );
        assert_eq!(list.data.len(), 236);
        for name in [fx(7), modes(7), fx(5), fx(13), modes(5)] {
            assert_eq!(m.get(&f, &name), start.get(&f, &name), "{name} unchanged");
        }
        assert_eq!(out_values(&m).unwrap().values.len(), out_values(&start).unwrap().values.len());
        assert_eq!(m.get(&b, &format!("Before {}", fx(15))), Some(record(Some(&Value::multi(&[PARTNER, CODEC])))));
        assert_eq!(m.get(&b, &format!("Before {}", fx(7))), Some(record(None)));
        assert_eq!(m.get(&b, &format!("Before {}", modes(7))), Some(record(Some(&Value::multi(&[DEFAULT_MODE])))));
    }

    #[test]
    fn a_discovery_only_endpoint_slot_sends_an_output_to_the_empty_stream_slot() {
        // Variant F: the endpoint slot is left alone; on the empty stream slot,
        // Candela's id in FX,13 and FX,5, and the default mode in MODES,5.
        let (start, m) = added_out('F');
        let f = fx_key(Flow::Render, OUT);
        for name in [fx(7), fx(15), modes(7)] {
            assert_eq!(m.get(&f, &name), start.get(&f, &name), "{name}");
        }
        assert_eq!(m.get(&f, "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},13"), Some(Value::multi(&["{a2c94e07-6b1d-4f38-9e52-d0b7f1c3a846}"])));
        assert_eq!(m.get(&f, "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},5"), Some(Value::text("{a2c94e07-6b1d-4f38-9e52-d0b7f1c3a846}")));
        assert_eq!(m.get(&f, "{d3993a3f-99c2-4402-b5ec-a92a0367664b},5"), Some(Value::multi(&[DEFAULT_MODE])));
        assert_eq!(m.get(&backup_key(Flow::Render, OUT), "Slot"), Some(Value::dword(5)));
        // The stream slot holds the driver's objects as in variant D: Candela
        // goes last there.
        let mut m = output('F');
        m.set(&f, &fx(13), Value::multi(&[STREAM_OBJECT])).set(&f, &modes(5), Value::multi(&[DEFAULT_MODE, MEDIA]));
        assert_eq!(add(&mut m, &ctx(), &out()), Code::Done);
        assert_eq!(m.get(&f, &fx(13)), Some(Value::multi(&[STREAM_OBJECT, OUT_STREAM])));
        assert_eq!(m.get(&f, &modes(5)), Some(Value::multi(&[DEFAULT_MODE, MEDIA])));
    }

    #[test]
    fn a_combined_bluetooth_output_gets_the_stream_slot_of_section_13_3() {
        let (start, m) = added_out('H');
        let f = fx_key(Flow::Render, OUT);
        assert_eq!(
            m.get(&f, "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},13"),
            Some(Value::multi(&["{62dc1a93-ae24-464c-a43e-452f824c4250}", "{a2c94e07-6b1d-4f38-9e52-d0b7f1c3a846}"]))
        );
        for name in [fx(5), fx(3), modes(5), modes(6)] {
            assert_eq!(m.get(&f, &name), start.get(&f, &name), "{name} unchanged");
        }
        for name in [fx(7), fx(15), modes(7)] {
            assert_eq!(m.get(&f, &name), None, "no endpoint-slot values: {name}");
        }
        let b = backup_key(Flow::Render, OUT);
        assert_eq!(m.get(&b, &format!("Before {}", fx(13))), Some(record(None)));
        assert_eq!(m.get(&b, &format!("Before {}", fx(5))), Some(record(Some(&Value::text(BLUETOOTH)))));
        assert_eq!(m.get(&b, &format!("Before {}", modes(5))), Some(record(Some(&Value::multi(&[DEFAULT_MODE])))));
        assert_eq!(m.get(&b, "Slot"), Some(Value::dword(5)));
        // Without the marker the endpoint slot, empty there, would be taken.
        let mut m = output('H');
        m.unset(&out().properties(), COMBINED_BLUETOOTH);
        assert_eq!(add(&mut m, &ctx(), &out()), Code::Done);
        assert_eq!(m.get(&f, &fx(15)), Some(Value::multi(&[OUT_CLASS])));
        // With the marker and a stream slot that can't be used: nothing.
        let mut start = output('H');
        start.unset(&f, &modes(5));
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &out()), Code::NoUsableSlot);
        same(&m, &start);
    }

    #[test]
    fn dll_paths_are_told_apart_as_section_10_3_says() {
        let w = r"C:\Windows";
        for inside in [
            r"C:\Windows\System32\x.dll",
            r"c:\windows\system32\DriverStore\FileRepository\a.inf_amd64_1\x.dll",
            r"%SystemRoot%\System32\x.dll",
            r"%windir%\system32\x.dll",
            "\"C:\\Windows\\System32\\x.dll\"",
            "C:/Windows/System32/x.dll",
            r"  C:\WINDOWS\SYSTEM32\X.DLL  ",
        ] {
            assert!(in_system32(inside, w), "{inside}");
            assert!(in_system32(inside, r"c:\windows\"), "{inside}");
        }
        for outside in [
            r"C:\Program Files\Thing\x.dll",
            r"C:\ProgramData\Thing\x.dll",
            r"C:\Users\someone\AppData\Local\x.dll",
            "x.dll",
            r"C:\Windows\SysWOW64\x.dll",
            r"C:\Windows\x.dll",
            r"C:\Windows\System32\..\Temp\x.dll",
            r"C:\Windows\System32\.\x.dll",
            r"%ProgramFiles%\x.dll",
            r"%SystemRoot%\System32\%x%.dll",
            r"\\?\C:\Windows\System32\x.dll",
            r"C:\Windows\System32\",
            r"C:\Windows\System32x\x.dll",
            r"D:\Windows\System32\x.dll",
            "",
        ] {
            assert!(!in_system32(outside, w), "{outside}");
        }
        assert!(!in_system32(r"C:\Windows\System32\x.dll", ""));
        // Classes by their registration.
        let mut m = output('D');
        let c = ctx();
        m.set(&server_key(ADD_ON), "", Value::text(r"C:\Program Files\Sound Thing\thingapo.dll"));
        let origin = |m: &Mock, class: &str| super::origin(m, &c, class, w).unwrap();
        assert_eq!(origin(&m, OUT_CLASS), Origin::Candela);
        assert_eq!(origin(&m, OURS), Origin::Candela);
        assert_eq!(origin(&m, DRIVER), Origin::Driver, "the driver store");
        assert_eq!(origin(&m, PARTNER), Origin::Driver, "System32 through a variable");
        assert_eq!(origin(&m, CODEC), Origin::Driver, "no registration");
        assert_eq!(origin(&m, &BLUETOOTH.to_ascii_uppercase()), Origin::Driver, "Windows' own");
        assert_eq!(origin(&m, "{889C03C8-ABAD-4004-BF0A-BC7BB825E166}"), Origin::Driver, "the proxy");
        assert_eq!(origin(&m, ADD_ON), Origin::AddOn("thingapo.dll".into()));
        m.set(&class_key(ADD_ON), "", Value::text("Thing's class"));
        assert_eq!(origin(&m, ADD_ON), Origin::AddOn("Thing's class".into()));
        m.set(&list_key(ADD_ON), "FriendlyName", Value::text("Sound Thing"));
        assert_eq!(origin(&m, ADD_ON), Origin::AddOn("Sound Thing".into()));
        m.set(&server_key(ADD_ON), "", Value::dword(1));
        assert_eq!(origin(&m, ADD_ON), Origin::AddOn("Sound Thing".into()), "a registration Candela doesn't understand");
        m.set(&server_key(ADD_ON), "", Value::text(""));
        assert_eq!(origin(&m, ADD_ON), Origin::Driver, "no DLL registered");
        assert_eq!(origin(&m, "not a class"), Origin::AddOn("not a class".into()));
    }

    #[test]
    fn an_output_with_another_programs_effects_is_refused_and_named() {
        let f = fx_key(Flow::Render, OUT);
        let thing = |m: &mut Mock, dll: &str| {
            m.set(&server_key(ADD_ON), "", Value::text(dll));
            m.set(&list_key(ADD_ON), "FriendlyName", Value::text("Sound Thing"));
        };
        let with = |variant: char, change: &dyn Fn(&mut Mock)| {
            let mut m = output(variant);
            change(&mut m);
            m
        };
        let cases: Vec<(Mock, Code, Option<&str>)> = vec![
            // Equalizer APO's two classes next to the driver's lists (section 13.1).
            (output('G'), Code::EqualizerApo, None),
            (
                with('D', &|m| {
                    m.set(&f, &fx(7), Value::text(&EQ_POST.to_ascii_lowercase()));
                }),
                Code::EqualizerApo,
                None,
            ),
            // Its record of this output's original objects, without its classes.
            (
                with('D', &|m| {
                    m.key(&format!(r"{EQUALIZER_APO_KEY}\{}", OUT.to_ascii_uppercase()));
                }),
                Code::EqualizerApo,
                None,
            ),
            // Another program's object, in any slot: by its DLL's folder.
            (
                with('D', &|m| {
                    m.set(&f, &fx(15), Value::multi(&[ADD_ON, PARTNER, CODEC]));
                    thing(m, r"C:\Program Files\Sound Thing\thingapo.dll");
                }),
                Code::AddOn,
                Some("Sound Thing"),
            ),
            (
                with('B', &|m| {
                    m.set(&f, &fx(13), Value::multi(&[ADD_ON])).set(&f, &modes(5), Value::multi(&[DEFAULT_MODE]));
                    thing(m, r"C:\ProgramData\Thing\thing.dll");
                }),
                Code::AddOn,
                Some("Sound Thing"),
            ),
            (
                with('C', &|m| {
                    m.set(&f, &fx(6), Value::text(ADD_ON)).set(&f, &modes(6), Value::multi(&[DEFAULT_MODE]));
                    thing(m, r"C:\Users\someone\AppData\Roaming\thing.dll");
                }),
                Code::AddOn,
                Some("Sound Thing"),
            ),
            (
                with('C', &|m| {
                    m.set(&f, &fx(19), Value::multi(&[ADD_ON]));
                    thing(m, "thing.dll");
                }),
                Code::AddOn,
                Some("Sound Thing"),
            ),
            (
                with('C', &|m| {
                    m.set(&f, &fx(2), Value::text(ADD_ON));
                    m.set(&server_key(ADD_ON), "", Value::text(r"C:\Program Files\Sonar\sonar.dll"));
                }),
                Code::AddOn,
                Some("sonar.dll"),
            ),
            // A microphone's class on an output: not understood.
            (
                with('C', &|m| {
                    m.set(&f, &fx(13), Value::multi(&[OURS_STREAM])).set(&f, &modes(5), Value::multi(&[DEFAULT_MODE]));
                }),
                Code::NotUnderstood,
                None,
            ),
        ];
        for (start, code, name) in cases {
            for job in [add as fn(&mut dyn Machine, &Ctx, &Endpoint) -> Code, allow_unsigned] {
                let mut m = start.clone();
                assert_eq!(job(&mut m, &ctx(), &out()), code);
                same(&m, &start);
                assert_eq!(m.restarts, 0);
            }
            if code == Code::AddOn {
                assert_eq!(add_on_name(&start, &ctx(), &out()).as_deref(), name);
            }
        }
        // The driver's objects, Windows' and Candela's own are no add-ons.
        let m = output('D');
        assert_eq!(add_on_name(&m, &ctx(), &out()), None);
    }

    #[test]
    fn an_output_set_to_a_coded_format_is_refused() {
        let ac3 = [0x92, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];
        let plus = [0x0a, 0, 0, 0, 0xea, 0x0c, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];
        for (format, code) in [
            (Some(device_format(0xfffe, FLOAT_FORMAT)), Code::Done),
            (Some(device_format(0xfffe, PCM_FORMAT)), Code::Done),
            (Some(device_format(1, [0; 16])), Code::Done),
            (Some(device_format(3, [0; 16])), Code::Done),
            (None, Code::Done),
            (Some(device_format(0xfffe, ac3)), Code::CodedFormat),
            (Some(device_format(0xfffe, plus)), Code::CodedFormat),
            (Some(device_format(0x0092, [0; 16])), Code::CodedFormat),
            (Some(Value { kind: REG_BINARY, data: device_format(0xfffe, FLOAT_FORMAT).data[..30].to_vec() }), Code::CodedFormat),
            (Some(Value { kind: REG_BINARY, data: vec![0; 5] }), Code::CodedFormat),
            (Some(Value::dword(1)), Code::CodedFormat),
        ] {
            let mut start = output('C');
            match &format {
                Some(v) => {
                    start.set(&out().properties(), DEVICE_FORMAT, v.clone());
                }
                None => start.unset(&out().properties(), DEVICE_FORMAT),
            }
            let mut m = start.clone();
            assert_eq!(add(&mut m, &ctx(), &out()), code, "{format:?}");
            if code != Code::Done {
                same(&m, &start);
                assert_eq!(m.restarts, 0);
            }
        }
    }

    #[test]
    fn output_refusals_change_nothing() {
        let f = fx_key(Flow::Render, OUT);
        let with = |variant: char, change: &dyn Fn(&mut Mock)| {
            let mut m = output(variant);
            change(&mut m);
            m
        };
        let cases: Vec<(Mock, Code)> = vec![
            (output('A'), Code::NoEffectsKey),
            (output('E'), Code::SettingsFramework),
            (with('B', &|m| m.switch = Some(1)), Code::EffectsOff),
            (with('B', &|m| m.build = Some(16299)), Code::OldWindows),
            (
                with('B', &|m| {
                    m.set(&endpoint_key(Flow::Render, OUT), "DeviceState", Value::dword(8));
                }),
                Code::NoEndpoint,
            ),
            (
                with('B', &|m| {
                    m.set(&f, &fx(15), Value::multi(&[OUT_CLASS]));
                }),
                Code::NotUnderstood,
            ),
            // Variant F, and a stream slot for discovery only as well.
            (
                with('F', &|m| {
                    m.set(&f, &fx(5), Value::text(STREAM_OBJECT));
                }),
                Code::NoUsableSlot,
            ),
            // Mode lists without the default mode.
            (
                with('C', &|m| {
                    m.set(&f, &modes(7), Value::multi(&[MEDIA]));
                    m.set(&f, &modes(5), Value::multi(&[MOVIE]));
                }),
                Code::NoUsableSlot,
            ),
        ];
        for (start, code) in cases {
            for job in [add as fn(&mut dyn Machine, &Ctx, &Endpoint) -> Code, allow_unsigned] {
                let mut m = start.clone();
                assert_eq!(job(&mut m, &ctx(), &out()), code);
                same(&m, &start);
                assert_eq!(m.restarts, 0);
            }
        }
    }

    #[test]
    fn adding_then_removing_gives_back_an_outputs_starting_state_exactly() {
        for variant in ['B', 'C', 'D', 'F', 'H'] {
            let (start, mut m) = added_out(variant);
            assert_eq!((m.restarts, m.verifies), (1, 1));
            assert_eq!(placed(&ctx(), &m.values(&out().fx()).unwrap()), Some(true), "variant {variant}");
            assert_eq!(remove(&mut m, &ctx(), &out()), Code::Done);
            same(&m, &start);
            assert_eq!(m.restarts, 2, "variant {variant}: one restart to add, one to remove");
        }
    }

    #[test]
    fn a_failure_half_way_leaves_the_output_as_it_was() {
        for variant in ['B', 'C', 'D', 'F', 'H'] {
            let start = output(variant);
            let mut probe = start.clone();
            assert_eq!(add(&mut probe, &ctx(), &out()), Code::Done);
            for n in 1..=probe.changes {
                let mut m = start.clone();
                m.fail_at = Some(n);
                let code = add(&mut m, &ctx(), &out());
                assert_ne!(code, Code::Done, "variant {variant}, change {n}");
                assert_eq!(out_values(&m), out_values(&start), "variant {variant}, change {n} failed ({code:?}): {:?}", m.log);
                assert!(!m.key_exists(&backup_key(Flow::Render, OUT)).unwrap(), "no backup left for an undone add");
            }
            let (_, added) = added_out(variant);
            let mut probe = added.clone();
            probe.changes = 0;
            assert_eq!(remove(&mut probe, &ctx(), &out()), Code::Done);
            for n in 1..=probe.changes {
                let mut m = added.clone();
                m.changes = 0;
                m.fail_at = Some(n);
                let first = remove(&mut m, &ctx(), &out());
                m.fail_at = None;
                assert_eq!(remove(&mut m, &ctx(), &out()), Code::Done, "variant {variant}, change {n} ({first:?})");
                same(&m, &start);
            }
        }
    }

    #[test]
    fn an_output_that_doesnt_play_or_isnt_as_before_is_taken_off_at_once() {
        use Verified::*;
        for (verified, code, restarts) in [
            (vec![NoStatus], Code::Blocked, 3),
            (vec![Created, NoStatus], Code::NotLoaded, 3),
            // Windows couldn't play to it: both slots tried, then nothing.
            (vec![PlaybackFailed], Code::PlaybackFailed, 3),
            (vec![NoStatus, PlaybackFailed], Code::PlaybackFailed, 3),
            (vec![SwitchedOff], Code::SwitchedOff, 2),
        ] {
            let mut start = output('D');
            start.verified = verified.into();
            let mut m = start.clone();
            assert_eq!(add(&mut m, &ctx(), &out()), code);
            same(&m, &start);
            assert_eq!(m.restarts, restarts, "{code:?}");
        }
        // It processed, but the mix format, a default output or the driver's
        // list changed meanwhile: taken off at once, no second try.
        let changes: [fn(&mut Mock); 4] = [
            |m| m.mix = Some(MixFormat { rate: 44_100, channels: 2, mask: 3 }),
            |m| m.defaults[1] = format!("{{0.0.0.00000000}}.{OUT2}"),
            |m| {
                m.set(&fx_key(Flow::Render, OUT), &fx(15), Value::multi(&[OUT_CLASS, CODEC, PARTNER]));
            },
            |m| {
                m.set(&fx_key(Flow::Render, OUT), &modes(7), Value::multi(&[DEFAULT_MODE, MEDIA]));
            },
        ];
        for (i, change) in changes.into_iter().enumerate() {
            let mut start = output('D');
            start.during_verify = Some(change);
            let mut m = start.clone();
            assert_eq!(add(&mut m, &ctx(), &out()), Code::NotAsBefore, "change {i}");
            assert_eq!((m.restarts, m.verifies), (2, 1), "change {i}");
            assert!(!m.key_exists(&backup_key(Flow::Render, OUT)).unwrap());
            let mut want = start.clone();
            change(&mut want);
            if i == 2 {
                // Reordered by someone else: kept so, without Candela.
                want.set(&fx_key(Flow::Render, OUT), &fx(15), Value::multi(&[CODEC, PARTNER]));
            }
            assert_eq!(out_values(&m), out_values(&want), "change {i}");
            assert!(!m.key_exists(RENDER_OWN_KEY).unwrap() && m.files.is_empty(), "change {i}");
        }
    }

    #[test]
    fn the_stream_slot_is_tried_when_an_outputs_endpoint_slot_doesnt_process() {
        let mut start = output('C');
        start.verified = [Verified::NoStatus, Verified::Loaded].into();
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &out()), Code::Done);
        let f = fx_key(Flow::Render, OUT);
        assert_eq!(m.get(&f, &fx(15)), None, "the endpoint slot as it was");
        assert_eq!(m.get(&f, &fx(13)), Some(Value::multi(&[OUT_STREAM])));
        assert_eq!(m.get(&f, &fx(5)), Some(Value::text(OUT_STREAM)));
        assert_eq!(m.get(&f, &modes(5)), Some(Value::multi(&[DEFAULT_MODE])));
        assert_eq!(m.get(&backup_key(Flow::Render, OUT), "Slot"), Some(Value::dword(5)));
        assert_eq!(m.restarts, 2);
        assert_eq!(remove(&mut m, &ctx(), &out()), Code::Done);
        same(&m, &start);
    }

    #[test]
    fn one_record_of_the_protected_mode_value_serves_microphones_and_outputs() {
        for found in [None, Some(Value::dword(0)), Some(Value::dword(1))] {
            let mut start = output('C');
            if let Some(v) = &found {
                start.set(AUDIO_KEY, PROTECTED, v.clone());
            }
            // The button for a microphone, then for an output: one record, kept
            // with the microphones' backups.
            let mut m = start.clone();
            assert_eq!(allow_unsigned(&mut m, &ctx(), &endpoint()), Code::Done);
            assert_eq!(allow_unsigned(&mut m, &ctx(), &out()), Code::Done);
            assert_eq!(m.get(BACKUP_KEY, PROTECTED_RECORD), Some(record(found.as_ref())));
            assert_eq!(m.get(RENDER_BACKUP_KEY, PROTECTED_RECORD), None, "no second record");
            assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
            assert_eq!(m.get(AUDIO_KEY, PROTECTED), Some(Value::dword(1)), "kept while the output has Candela");
            assert_eq!(remove(&mut m, &ctx(), &out()), Code::Done);
            assert_eq!(m.get(AUDIO_KEY, PROTECTED), found);
            same(&m, &start);
            // The button for an output only, a microphone added later, the output
            // taken off first.
            let mut m = start.clone();
            assert_eq!(allow_unsigned(&mut m, &ctx(), &out()), Code::Done);
            assert_eq!(m.get(BACKUP_KEY, PROTECTED_RECORD), Some(record(found.as_ref())));
            assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done);
            assert_eq!(remove(&mut m, &ctx(), &out()), Code::Done);
            assert_eq!(m.get(AUDIO_KEY, PROTECTED), Some(Value::dword(1)), "kept while the microphone has Candela");
            assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
            same(&m, &start);
            // Removing everything puts it back as well.
            let mut m = start.clone();
            assert_eq!(allow_unsigned(&mut m, &ctx(), &out()), Code::Done);
            assert_eq!(add(&mut m, &ctx(), &second()), Code::Done);
            assert_eq!(remove_all(&mut m, &ctx()), Code::Done);
            same(&m, &start);
            // A removal stopped half-way, then done again: the value back all
            // the same.
            let mut added = start.clone();
            assert_eq!(allow_unsigned(&mut added, &ctx(), &out()), Code::Done);
            added.changes = 0;
            let mut probe = added.clone();
            assert_eq!(remove(&mut probe, &ctx(), &out()), Code::Done);
            for n in 1..=probe.changes {
                let mut m = added.clone();
                m.fail_at = Some(n);
                let first = remove(&mut m, &ctx(), &out());
                m.fail_at = None;
                assert_eq!(remove(&mut m, &ctx(), &out()), Code::Done, "change {n} ({first:?})");
                assert_eq!(m.get(AUDIO_KEY, PROTECTED), found, "change {n}");
                same(&m, &start);
            }
            // The button for an output that then doesn't work: the value back at
            // once, as nothing else has Candela.
            let mut fails = start.clone();
            fails.verified = [Verified::NoStatus].into();
            let mut m = fails.clone();
            assert_eq!(allow_unsigned(&mut m, &ctx(), &out()), Code::NotLoaded);
            same(&m, &fails);
        }
    }

    #[test]
    fn the_shared_parts_stay_while_a_microphone_or_an_output_uses_them() {
        let start = output('D');
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &out()), Code::Done);
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(add(&mut m, &ctx(), &out2()), Code::Done);
        assert_eq!(m.get(&out2().fx(), &fx(15)), Some(Value::multi(&[OUT_CLASS, PARTNER])));
        assert_eq!(remove(&mut m, &ctx(), &out()), Code::Done);
        assert_eq!(out_values(&m), out_values(&start));
        assert_eq!(remove(&mut m, &ctx(), &out2()), Code::Done);
        // The microphone still has Candela: the classes, the file and both kinds'
        // keys stay.
        for class in [OURS, OUT_CLASS] {
            assert!(m.key_exists(&class_key(class)).unwrap());
        }
        assert!(m.key_exists(RENDER_OWN_KEY).unwrap() && m.key_exists(OWN_KEY).unwrap());
        assert_eq!(m.files, [FILE]);
        assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
        same(&m, &start);
    }

    #[test]
    fn an_outputs_settings_and_status_go_with_it() {
        let (start, mut m) = added_out('C');
        m.set(RENDER_SETTINGS_KEY, OUT, Value::text("{}")).set(RENDER_STATUS_KEY, OUT, Value::text("{}"));
        m.set(SETTINGS_KEY, OUT, Value::text("a microphone's value of the same name stays"));
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(remove(&mut m, &ctx(), &out()), Code::Done);
        assert_eq!(m.get(RENDER_SETTINGS_KEY, OUT), None);
        assert_eq!(m.get(RENDER_STATUS_KEY, OUT), None);
        assert!(m.get(SETTINGS_KEY, OUT).is_some());
        assert_eq!(remove(&mut m, &ctx(), &endpoint()), Code::Done);
        same(&m, &start);
    }

    #[test]
    fn removing_everything_restores_microphones_and_outputs() {
        let mut start = output('D');
        start.set(AUDIO_KEY, PROTECTED, Value::dword(0));
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &out()), Code::Done);
        assert_eq!(add(&mut m, &ctx(), &endpoint()), Code::Done);
        assert_eq!(allow_unsigned(&mut m, &ctx(), &out2()), Code::Done);
        m.in_use = true;
        assert_eq!(remove_all(&mut m, &ctx()), Code::Done);
        same(&m, &start);
        // An output naming Candela without a backup loses Candela's id too.
        let mut m = start.clone();
        assert_eq!(add(&mut m, &ctx(), &out()), Code::Done);
        m.set(&out2().fx(), &fx(15), Value::multi(&[OUT_CLASS, PARTNER]));
        assert_eq!(remove_all(&mut m, &ctx()), Code::Done);
        same(&m, &start);
    }

    #[test]
    fn an_outputs_values_changed_since_keep_the_change_without_candela() {
        let f = fx_key(Flow::Render, OUT);
        // Another object joins after the driver's: kept, in its place.
        let (start, mut m) = added_out('D');
        m.set(&f, &fx(15), Value::multi(&[OUT_CLASS, PARTNER, CODEC, OTHER]));
        assert_eq!(remove(&mut m, &ctx(), &out()), Code::Done);
        assert_eq!(m.get(&f, &fx(15)), Some(Value::multi(&[PARTNER, CODEC, OTHER])));
        assert_eq!(m.get(&f, &fx(13)), start.get(&f, &fx(13)));
        // On an empty slot that another object joined since: Candela's mode list
        // stays with it.
        let (start, mut m) = added_out('B');
        m.set(&f, &fx(15), Value::multi(&[OUT_CLASS, OTHER]));
        assert_eq!(remove(&mut m, &ctx(), &out()), Code::Done);
        assert_eq!(m.get(&f, &fx(15)), Some(Value::multi(&[OTHER])));
        assert_eq!(m.get(&f, &fx(7)), start.get(&f, &fx(7)));
        assert_eq!(m.get(&f, &modes(7)), Some(Value::multi(&[DEFAULT_MODE])));
        // A driver update rewrote the key: nothing written back.
        let (_, mut m) = added_out('D');
        let rewritten = output('C').keys[&f.to_ascii_lowercase()].clone();
        m.keys.insert(f.to_ascii_lowercase(), rewritten.clone());
        let log = m.log.len();
        assert_eq!(remove(&mut m, &ctx(), &out()), Code::Done);
        assert_eq!(out_values(&m), Some(rewritten));
        assert!(m.log[log..].iter().all(|l| !l.contains("MMDevices")), "{:?}", &m.log[log..]);
    }

    #[test]
    fn the_guard_keeps_outputs_to_section_11() {
        let start = output('D');
        let mut m = start.clone();
        let c = ctx();
        let f = fx_key(Flow::Render, OUT);
        let props = out().properties();
        let mut g = Guarded::new(&mut m, Policy::new(&c, &[(Flow::Render, OUT)]));
        // Never: the old slots, the page, the mode slot, the offload slots and their
        // lists, the switch, the formats, other endpoints, other programs' keys.
        let mut refused: Vec<(String, String)> =
            [1, 2, 3, 6, 11, 12, 14, 19, 20].into_iter().map(|pid| (f.clone(), fx(pid))).collect();
        refused.extend([6, 11, 12].into_iter().map(|pid| (f.clone(), modes(pid))));
        refused.extend([
            (f.clone(), SWITCH.to_string()),
            (props.clone(), SWITCH.to_string()),
            (props.clone(), DEVICE_FORMAT.to_string()),
            (props.clone(), COMBINED_BLUETOOTH.to_string()),
            (props.clone(), FORM_FACTOR.to_string()),
            (endpoint_key(Flow::Render, OUT), "DeviceState".to_string()),
            (fx_key(Flow::Render, OUT2), fx(15)),
            (fx_key(Flow::Capture, GUID), fx(15)),
            (fx_key(Flow::Capture, OUT), fx(15)),
            (format!(r"{EQUALIZER_APO_KEY}\{OUT}"), String::new()),
            (server_key(PARTNER), String::new()),
            (list_key(PARTNER), "Flags".to_string()),
            (AUDIO_KEY.to_string(), PROTECTED.to_string()),
            (r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Audio".to_string(), "x".to_string()),
            (r"SOFTWARE\Microsoft\Multimedia\Audio".to_string(), "x".to_string()),
        ]);
        for (path, name) in &refused {
            assert!(g.write(path, name, &Value::multi(&[OUT_CLASS])).is_err(), "write {path} {name}");
            assert!(g.delete_value(path, name).is_err(), "delete {path} {name}");
        }
        // The driver's objects: never dropped, replaced, reordered or followed by
        // Candela in the endpoint list, nor led by Candela in the stream list.
        for list in [
            vec![OUT_CLASS],
            vec![PARTNER, CODEC, OUT_CLASS],
            vec![PARTNER, OUT_CLASS, CODEC],
            vec![OUT_CLASS, CODEC, PARTNER],
            vec![OUT_CLASS, PARTNER],
            vec![OUT_CLASS, PARTNER, CODEC, OTHER],
            vec![OTHER, PARTNER, CODEC],
        ] {
            assert!(g.write(&f, &fx(15), &Value::multi(&list)).is_err(), "FX,15 = {list:?}");
        }
        assert!(g.delete_value(&f, &fx(15)).is_err(), "the driver's list");
        assert!(g.write(&f, &fx(13), &Value::multi(&[OUT_STREAM, STREAM_OBJECT])).is_err());
        assert!(g.write(&f, &fx(7), &Value::text(OTHER)).is_err(), "another object's classic value");
        // Mode lists of slots with the driver's objects in them.
        assert!(g.write(&f, &modes(7), &Value::multi(&[DEFAULT_MODE])).is_err());
        assert!(g.delete_value(&f, &modes(5)).is_err());
        drop(g);
        same(&m, &start);
        // What it allows: Candela first in the endpoint list, last in the stream
        // list, and out again.
        let mut g = Guarded::new(&mut m, Policy::new(&c, &[(Flow::Render, OUT)]));
        assert!(g.write(&f, &fx(15), &Value::multi(&[OUT_CLASS, PARTNER, CODEC])).is_ok());
        assert!(g.write(&f, &fx(15), &Value::multi(&[PARTNER, CODEC])).is_ok());
        assert!(g.write(&f, &fx(13), &Value::multi(&[STREAM_OBJECT, OUT_STREAM])).is_ok());
        drop(g);
        // On an empty slot: Candela's list, classic value and mode list, and back.
        let mut m = output('B');
        let mut g = Guarded::new(&mut m, Policy::new(&c, &[(Flow::Render, OUT)]));
        assert!(g.write(&f, &fx(15), &Value::multi(&[OUT_CLASS])).is_ok());
        assert!(g.write(&f, &fx(7), &Value::text(OUT_CLASS)).is_ok());
        assert!(g.write(&f, &modes(7), &Value::multi(&[DEFAULT_MODE])).is_ok());
        assert!(g.delete_value(&f, &modes(7)).is_ok());
        assert!(g.delete_value(&f, &fx(15)).is_ok());
        // A classic value that the description doesn't explain blocks its slot.
        let mut m = output('B');
        m.set(&f, &fx(7), Value::dword(5));
        let mut g = Guarded::new(&mut m, Policy::new(&c, &[(Flow::Render, OUT)]));
        assert!(g.write(&f, &fx(15), &Value::multi(&[OUT_CLASS])).is_err());
    }

    #[test]
    fn every_output_job_keeps_to_the_allowed_places() {
        let endpoints = [(Flow::Render, OUT), (Flow::Render, OUT2)];
        for variant in ['B', 'C', 'D', 'F', 'H'] {
            for verified in [Verified::Loaded, Verified::NoStatus, Verified::PlaybackFailed] {
                let mut m = output(variant);
                m.verified = [verified].into();
                add(&mut m, &ctx(), &out());
                allow_unsigned(&mut m, &ctx(), &out());
                add(&mut m, &ctx(), &out2());
                remove(&mut m, &ctx(), &out());
                add(&mut m, &ctx(), &out());
                remove_all(&mut m, &ctx());
                assert!(!m.log.is_empty());
                for line in &m.log {
                    assert!(allowed(line, &endpoints), "variant {variant}: {line}");
                    assert!(!line.to_ascii_lowercase().contains(&CAPTURE.to_ascii_lowercase()), "{line}");
                    for pid in [1, 2, 3, 6, 11, 12, 14, 19, 20] {
                        assert!(!line.ends_with(&format!("|{}", fx(pid))), "{line}");
                    }
                }
                // The other output's values only by its own jobs.
                let mut m = output(variant);
                m.verified = [verified].into();
                add(&mut m, &ctx(), &out());
                remove(&mut m, &ctx(), &out());
                for line in &m.log {
                    assert!(allowed(line, &[(Flow::Render, OUT)]), "variant {variant}: {line}");
                }
            }
        }
    }

    #[test]
    fn the_card_learns_of_offload_slots_and_of_candelas_place() {
        let (_, m) = added_out('D');
        let c = ctx();
        let mut values = m.values(&out().fx()).unwrap();
        assert!(!offloaded(&values));
        assert_eq!(placed(&c, &values), Some(true));
        values.push((fx(19), Value::multi(&[PARTNER])));
        assert!(offloaded(&values));
        values.push((fx(11), Value::text(NO_CLASS)));
        assert!(offloaded(&values));
        // Moved behind the driver's objects by another program.
        let at = values.iter().position(|(n, _)| n.eq_ignore_ascii_case(&fx(15))).unwrap();
        values[at].1 = Value::multi(&[PARTNER, CODEC, OUT_CLASS]);
        assert_eq!(placed(&c, &values), Some(false));
        values[at].1 = Value::multi(&[PARTNER, CODEC]);
        assert_eq!(placed(&c, &values), None);
        // In the stream list: last.
        let (_, m) = added_out('H');
        let mut values = m.values(&out().fx()).unwrap();
        assert_eq!(placed(&c, &values), Some(true));
        let at = values.iter().position(|(n, _)| n.eq_ignore_ascii_case(&fx(13))).unwrap();
        values[at].1 = Value::multi(&[OUT_STREAM, BLUETOOTH]);
        assert_eq!(placed(&c, &values), Some(false));
        assert!(!offloaded(&[(fx(12), Value::text(NO_CLASS)), (fx(20), Value::multi::<&str>(&[]))]));
    }
}
