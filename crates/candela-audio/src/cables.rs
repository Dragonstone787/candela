//! Virtual audio cables on this PC: VB-Audio's VB-CABLE, which the stream mix
//! can go into (`mixes`, the cable route), and other virtual cables found along
//! the way (VB-Audio's A, B, C and D cables, its Hi-Fi cable, Voicemeeter's
//! inputs). Candela installs none of them: VB-CABLE comes from VB-Audio's own
//! installer, and Candela only looks for what is there.
//!
//! A virtual cable is a pair of endpoints on one sound adapter: what is played
//! into its playback endpoint ("CABLE Input") comes out of its recording
//! endpoint ("CABLE Output"), where programs record it as a microphone.
//!
//! **Matching.** An endpoint's name can be renamed in Windows' Sound settings,
//! so names are the last resort. In order:
//!
//! 1. the hardware id of the adapter (the device node above the endpoint, read
//!    from the registry's device list): `VBAudioVACWDM` is VB-CABLE, and any id
//!    starting with `VBAudio` is one of VB-Audio's devices;
//! 2. the adapter's own name (the endpoint's "device interface" name, which
//!    renaming the endpoint doesn't change): "VB-Audio Virtual Cable";
//! 3. the endpoint's full name, "CABLE Input (VB-Audio Virtual Cable)": the
//!    adapter's name in its last brackets, or a name starting with "CABLE
//!    Input" or "CABLE Output". VB-Audio's drivers name their endpoints in
//!    English in every language of Windows, and Windows puts the adapter's name
//!    in brackets in every language.
//!
//! The endpoints are paired by their adapter: its device node where it is known,
//! else the family and the adapter's name. [`classify`] is plain Rust, tested
//! everywhere; [`find`] reads the facts on Windows and finds nothing elsewhere.

use serde::Serialize;

/// The page VB-CABLE is downloaded from (VB-Audio's own; Candela never
/// downloads it).
pub const VB_CABLE_URL: &str = "https://vb-audio.com/Cable/";
/// VB-CABLE's adapter's hardware id.
pub const VB_CABLE_HARDWARE_ID: &str = "VBAudioVACWDM";
/// The start of every VB-Audio device's hardware id.
const VB_AUDIO_HARDWARE: &str = "vbaudio";
/// VB-CABLE's adapter's name.
pub const VB_CABLE_ADAPTER: &str = "VB-Audio Virtual Cable";

/// What Windows tells about one active endpoint.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// Its id ("{0.0.0.00000000}.{…}").
    pub id: String,
    /// Its full name, as Windows shows it ("CABLE Input (VB-Audio Virtual Cable)").
    pub name: String,
    /// A playback endpoint (an output); else a recording one (an input).
    pub playback: bool,
    /// The adapter's own name ("VB-Audio Virtual Cable"), when Windows gave it.
    pub adapter: Option<String>,
    /// The adapter's device node ("ROOT\MEDIA\0000"), when Windows gave it.
    pub node: Option<String>,
    /// The adapter's hardware ids, when they could be read.
    pub hardware_ids: Vec<String>,
}

/// One endpoint of a cable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
}

/// A virtual cable found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Cable {
    /// Which kind: `vb_cable` (VB-CABLE), `vb_cable_letter` (VB-Audio's A, B, C
    /// or D cable), `hifi` (VB-Audio's Hi-Fi cable), `voicemeeter` (one of
    /// Voicemeeter's virtual inputs) or `vb_audio` (another VB-Audio device).
    pub family: &'static str,
    /// What to call it ("VB-CABLE", "VB-Audio Cable A").
    pub name: String,
    /// Where programs play into it ("CABLE Input").
    pub playback: Option<Endpoint>,
    /// Where programs record it ("CABLE Output").
    pub recording: Option<Endpoint>,
    /// How it was recognised: `hardware_id`, `adapter` or `name`.
    pub matched_by: &'static str,
}

impl Cable {
    /// Both ends are there: sound played into it can be recorded.
    pub fn complete(&self) -> bool {
        self.playback.is_some() && self.recording.is_some()
    }
}

/// The virtual cables on this PC.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Found {
    /// VB-CABLE, when it is installed.
    pub vb_cable: Option<Cable>,
    /// Other virtual cables.
    pub others: Vec<Cable>,
}

impl Found {
    /// Every cable both of whose ends are there, VB-CABLE first: those the
    /// stream mix can go into.
    pub fn usable(&self) -> impl Iterator<Item = &Cable> {
        self.vb_cable.iter().chain(&self.others).filter(|c| c.complete())
    }

    /// The cable whose playback endpoint is `id`.
    pub fn by_playback(&self, id: &str) -> Option<&Cable> {
        self.vb_cable
            .iter()
            .chain(&self.others)
            .find(|c| c.playback.as_ref().is_some_and(|p| p.id.eq_ignore_ascii_case(id)))
    }
}

/// A family of VB-Audio's: its key, what to call a cable of it, and how its
/// adapter is named (lower case; `prefix`: the start of the name).
struct Family {
    key: &'static str,
    adapter: &'static str,
    prefix: bool,
}

/// The families known by their adapter's name, VB-CABLE first.
const FAMILIES: &[Family] = &[
    Family { key: "vb_cable", adapter: "vb-audio virtual cable", prefix: false },
    Family { key: "vb_cable_letter", adapter: "vb-audio cable ", prefix: true },
    Family { key: "hifi", adapter: "vb-audio hi-fi cable", prefix: false },
    Family { key: "voicemeeter", adapter: "vb-audio voicemeeter", prefix: true },
];

/// The adapter's name in the last brackets of an endpoint's full name
/// ("CABLE Input (VB-Audio Virtual Cable)" → "VB-Audio Virtual Cable").
pub fn adapter_in_name(name: &str) -> Option<&str> {
    let name = name.trim_end();
    let inner = name.strip_suffix(')')?;
    // The bracket that opens the last group, counting nested ones.
    let mut depth = 0usize;
    for (i, c) in inner.char_indices().rev() {
        match c {
            ')' => depth += 1,
            '(' if depth == 0 => return Some(inner[i + 1..].trim()).filter(|s| !s.is_empty()),
            '(' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The family an adapter's name belongs to.
fn family_of(adapter: &str) -> Option<&'static str> {
    let lower = adapter.trim().to_lowercase();
    FAMILIES
        .iter()
        .find(|f| if f.prefix { lower.starts_with(f.adapter) && lower.len() > f.adapter.len() } else { lower == f.adapter })
        .map(|f| f.key)
}

/// What one endpoint is: its family, the adapter's name to call it by, and how
/// it was recognised; `None` for an endpoint that isn't a virtual cable's.
fn recognise(f: &Facts) -> Option<(&'static str, String, &'static str)> {
    let named = adapter_in_name(&f.name).map(str::to_string);
    let adapter = f.adapter.clone().filter(|a| !a.trim().is_empty());
    let shown = adapter.clone().or_else(|| named.clone()).unwrap_or_else(|| f.name.clone());
    // 1. The hardware id.
    if f.hardware_ids.iter().any(|h| h.eq_ignore_ascii_case(VB_CABLE_HARDWARE_ID)) {
        return Some(("vb_cable", shown, "hardware_id"));
    }
    let vb_audio = f.hardware_ids.iter().any(|h| h.to_lowercase().starts_with(VB_AUDIO_HARDWARE));
    if vb_audio {
        let family = family_of(&shown).filter(|&k| k != "vb_cable").unwrap_or("vb_audio");
        return Some((family, shown, "hardware_id"));
    }
    // 2. The adapter's own name.
    if let Some(a) = &adapter
        && let Some(family) = family_of(a)
    {
        return Some((family, a.clone(), "adapter"));
    }
    // 3. The endpoint's name.
    if let Some(a) = &named
        && let Some(family) = family_of(a)
    {
        return Some((family, a.clone(), "name"));
    }
    let lower = f.name.trim().to_lowercase();
    if adapter.is_none() && named.is_none() && (lower.starts_with("cable input") || lower.starts_with("cable output")) {
        return Some(("vb_cable", VB_CABLE_ADAPTER.to_string(), "name"));
    }
    None
}

/// What to call a cable of `family` on adapter `adapter`.
fn cable_name(family: &str, adapter: &str) -> String {
    match family {
        "vb_cable" => "VB-CABLE".to_string(),
        _ => adapter.strip_prefix("VB-Audio ").map_or_else(|| adapter.to_string(), |rest| {
            if family == "voicemeeter" { rest.to_string() } else { format!("VB-Audio {rest}") }
        }),
    }
}

/// The better of two endpoints for one end of a cable: VB-CABLE's
/// "CABLE In 16ch" is a second playback endpoint for multichannel sound, so a
/// name with "16ch" comes after one without.
fn better(a: &Endpoint, b: &Endpoint) -> bool {
    let many = |e: &Endpoint| e.name.to_lowercase().contains("16ch");
    many(a) && !many(b)
}

/// The cables among the endpoints.
pub fn classify(facts: &[Facts]) -> Found {
    // By adapter: its node, or its family and name.
    let mut groups: Vec<(String, Cable)> = Vec::new();
    for f in facts {
        let Some((family, adapter, how)) = recognise(f) else { continue };
        let key = f.node.as_deref().map_or_else(|| format!("{family}|{}", adapter.to_lowercase()), str::to_lowercase);
        let at = match groups.iter().position(|(k, _)| *k == key) {
            Some(i) => i,
            None => {
                groups.push((key, Cable { family, name: cable_name(family, &adapter), playback: None, recording: None, matched_by: how }));
                groups.len() - 1
            }
        };
        let cable = &mut groups[at].1;
        // The strongest way any of its endpoints was recognised.
        let rank = |m: &str| ["name", "adapter", "hardware_id"].iter().position(|x| *x == m).unwrap_or(0);
        if rank(how) > rank(cable.matched_by) {
            cable.matched_by = how;
        }
        if family == "vb_cable" {
            cable.family = family;
            cable.name = cable_name(family, &adapter);
        }
        let end = Endpoint { id: f.id.clone(), name: f.name.clone() };
        let slot = if f.playback { &mut cable.playback } else { &mut cable.recording };
        match slot {
            Some(had) if better(had, &end) => *slot = Some(end),
            Some(_) => {}
            None => *slot = Some(end),
        }
    }
    let mut found = Found::default();
    for (_, cable) in groups {
        if cable.family == "vb_cable" && found.vb_cable.is_none() {
            found.vb_cable = Some(cable);
        } else {
            found.others.push(cable);
        }
    }
    found
}

/// The demo's pretended VB-CABLE, on the demo's sound devices
/// (`devices::demo_list`).
pub fn demo() -> Found {
    classify(&[
        Facts {
            id: "demo-out-cable".into(),
            name: "CABLE Input (VB-Audio Virtual Cable)".into(),
            playback: true,
            adapter: Some(VB_CABLE_ADAPTER.into()),
            node: Some("ROOT\\MEDIA\\0000".into()),
            hardware_ids: vec![VB_CABLE_HARDWARE_ID.into()],
        },
        Facts {
            id: "demo-in-cable".into(),
            name: "CABLE Output (VB-Audio Virtual Cable)".into(),
            playback: false,
            adapter: Some(VB_CABLE_ADAPTER.into()),
            node: Some("ROOT\\MEDIA\\0000".into()),
            hardware_ids: vec![VB_CABLE_HARDWARE_ID.into()],
        },
    ])
}

/// The virtual cables on this PC now. Windows lists its endpoints; elsewhere
/// there are none to find (Linux makes its own virtual devices, `mixes`'
/// PipeWire plan).
pub fn find() -> Result<Found, String> {
    #[cfg(windows)]
    {
        windows::facts().map(|f| classify(&f))
    }
    #[cfg(not(windows))]
    {
        Ok(Found::default())
    }
}

#[cfg(windows)]
mod windows {
    use super::Facts;
    use crate::backend::wasapi::{Com, device_id, device_name};
    use windows::Win32::Devices::FunctionDiscovery::PKEY_DeviceInterface_FriendlyName;
    use windows::Win32::Foundation::{ERROR_SUCCESS, PROPERTYKEY};
    use windows::Win32::Media::Audio::{
        DEVICE_STATE_ACTIVE, IMMDeviceEnumerator, IMMEndpoint, MMDeviceEnumerator, eAll, eRender,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, STGM_READ};
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_MULTI_SZ, RegGetValueW};
    use windows::core::{GUID, HSTRING, Interface, w};

    /// An endpoint's device path (`{1}.ROOT\MEDIA\0000`): the adapter's device
    /// node after `{n}.` (`wasapi_devices::DEVICE_PATH`).
    const DEVICE_PATH: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
        pid: 2,
    };

    /// The device node in a device path (`{1}.ROOT\MEDIA\0000` → `ROOT\MEDIA\0000`).
    pub(super) fn node_in_path(path: &str) -> Option<&str> {
        let rest = path.strip_prefix('{')?;
        let (_, node) = rest.split_once("}.")?;
        Some(node).filter(|n| !n.is_empty() && !n.contains(['\0', '/']) && !n.contains(".."))
    }

    /// A device node's hardware ids, from the registry's device list (readable
    /// by every user).
    fn hardware_ids(node: &str) -> Vec<String> {
        let key = HSTRING::from(format!("SYSTEM\\CurrentControlSet\\Enum\\{node}"));
        let mut buf = vec![0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: a buffer of ours with its size in bytes; the key's name
        // outlives the call.
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &key,
                w!("HardwareID"),
                RRF_RT_REG_MULTI_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        if r != ERROR_SUCCESS {
            return Vec::new();
        }
        let n = (len as usize / 2).min(buf.len());
        String::from_utf16_lossy(&buf[..n])
            .split('\0')
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .collect()
    }

    /// Every active endpoint with what Windows tells about it.
    pub(super) fn facts() -> Result<Vec<Facts>, String> {
        let _com = Com::init();
        // SAFETY: COM is joined on this thread (or was already); COM calls on
        // valid interfaces; the PROPVARIANTs free themselves.
        unsafe {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("the sound devices can't be opened: {}", e.message()))?;
            let all = enumerator
                .EnumAudioEndpoints(eAll, DEVICE_STATE_ACTIVE)
                .map_err(|e| format!("listing the sound devices: {}", e.message()))?;
            let mut out = Vec::new();
            for i in 0..all.GetCount().unwrap_or(0) {
                let Ok(device) = all.Item(i) else { continue };
                let Some(id) = device_id(&device) else { continue };
                let Ok(flow) = device.cast::<IMMEndpoint>().and_then(|e| e.GetDataFlow()) else { continue };
                let store = device.OpenPropertyStore(STGM_READ).ok();
                let read = |key: &PROPERTYKEY| {
                    store.as_ref().and_then(|s| s.GetValue(key).ok()).map(|v| v.to_string()).filter(|v| !v.is_empty())
                };
                let node = read(&DEVICE_PATH).and_then(|p| node_in_path(&p).map(str::to_string));
                out.push(Facts {
                    name: device_name(&device).unwrap_or_else(|| id.clone()),
                    id,
                    playback: flow == eRender,
                    adapter: read(&PKEY_DeviceInterface_FriendlyName),
                    hardware_ids: node.as_deref().map(hardware_ids).unwrap_or_default(),
                    node,
                });
            }
            Ok(out)
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn the_node_is_read_from_the_device_path() {
            assert_eq!(super::node_in_path("{1}.ROOT\\MEDIA\\0000"), Some("ROOT\\MEDIA\\0000"));
            assert_eq!(super::node_in_path("ROOT\\MEDIA\\0000"), None);
            assert_eq!(super::node_in_path("{1}.ROOT\\..\\x"), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(id: &str, name: &str, playback: bool) -> Facts {
        Facts { id: id.into(), name: name.into(), playback, ..Facts::default() }
    }

    #[test]
    fn the_adapter_is_the_last_bracket_of_a_name() {
        assert_eq!(adapter_in_name("CABLE Input (VB-Audio Virtual Cable)"), Some("VB-Audio Virtual Cable"));
        assert_eq!(adapter_in_name("Mic (USB (Rear)) (Realtek(R) Audio)"), Some("Realtek(R) Audio"));
        assert_eq!(adapter_in_name("Stream"), None);
        assert_eq!(adapter_in_name("Broken (x"), None);
        assert_eq!(adapter_in_name("Empty ()"), None);
    }

    #[test]
    fn vb_cable_is_found_by_its_hardware_id_even_when_renamed() {
        let hw = vec!["VBAudioVACWDM".to_string()];
        let facts = [
            Facts { node: Some("ROOT\\MEDIA\\0003".into()), hardware_ids: hw.clone(), ..end("out", "Stream", true) },
            Facts { node: Some("ROOT\\MEDIA\\0003".into()), hardware_ids: hw, ..end("in", "Stream mic", false) },
            end("spk", "Speakers (Realtek(R) Audio)", true),
        ];
        let found = classify(&facts);
        let cable = found.vb_cable.as_ref().unwrap();
        assert_eq!((cable.name.as_str(), cable.matched_by, cable.family), ("VB-CABLE", "hardware_id", "vb_cable"));
        assert_eq!(cable.playback.as_ref().unwrap().id, "out");
        assert_eq!(cable.recording.as_ref().unwrap().name, "Stream mic");
        assert!(cable.complete() && found.others.is_empty());
        assert_eq!(found.by_playback("OUT").map(|c| c.name.as_str()), Some("VB-CABLE"));
    }

    #[test]
    fn vb_cable_is_found_by_its_adapter_or_its_name() {
        // Renamed endpoints keep their adapter's name.
        let adapter = Some(VB_CABLE_ADAPTER.to_string());
        let found = classify(&[
            Facts { adapter: adapter.clone(), ..end("a", "Stream", true) },
            Facts { adapter, ..end("b", "Stream out", false) },
        ]);
        assert_eq!(found.vb_cable.as_ref().map(|c| (c.matched_by, c.complete())), Some(("adapter", true)));
        // Names only: the bracket, or the endpoint's own words.
        let found = classify(&[
            end("a", "CABLE Input (VB-Audio Virtual Cable)", true),
            end("b", "CABLE Output (VB-Audio Virtual Cable)", false),
        ]);
        assert_eq!(found.vb_cable.as_ref().map(|c| (c.matched_by, c.complete())), Some(("name", true)));
        let found = classify(&[end("a", "CABLE Input", true)]);
        let cable = found.vb_cable.unwrap();
        assert!(!cable.complete(), "only one end");
        assert_eq!(found.others.len(), 0);
        // Not a cable.
        assert_eq!(classify(&[end("x", "Cable modem audio (Realtek(R) Audio)", true)]), Found::default());
    }

    #[test]
    fn the_16_channel_input_comes_after_the_plain_one() {
        let found = classify(&[
            end("16", "CABLE In 16ch (VB-Audio Virtual Cable)", true),
            end("in", "CABLE Input (VB-Audio Virtual Cable)", true),
            end("out", "CABLE Output (VB-Audio Virtual Cable)", false),
        ]);
        assert_eq!(found.vb_cable.unwrap().playback.unwrap().id, "in");
    }

    #[test]
    fn other_virtual_cables_are_listed_apart() {
        let found = classify(&[
            end("a-in", "CABLE-A Input (VB-Audio Cable A)", true),
            end("a-out", "CABLE-A Output (VB-Audio Cable A)", false),
            end("b-in", "CABLE-B Input (VB-Audio Cable B)", true),
            end("vm-in", "VoiceMeeter Input (VB-Audio VoiceMeeter VAIO)", true),
            end("vm-out", "VoiceMeeter Output (VB-Audio VoiceMeeter VAIO)", false),
            end("aux", "VoiceMeeter Aux Input (VB-Audio VoiceMeeter AUX VAIO)", true),
            end("hifi", "Hi-Fi Cable Input (VB-Audio Hi-Fi Cable)", true),
            Facts { hardware_ids: vec!["VBAudioSomethingNew".into()], ..end("new", "New thing (Something)", true) },
        ]);
        assert!(found.vb_cable.is_none());
        let names: Vec<(&str, &str, bool)> = found.others.iter().map(|c| (c.name.as_str(), c.family, c.complete())).collect();
        assert_eq!(
            names,
            [
                ("VB-Audio Cable A", "vb_cable_letter", true),
                ("VB-Audio Cable B", "vb_cable_letter", false),
                ("VoiceMeeter VAIO", "voicemeeter", true),
                ("VoiceMeeter AUX VAIO", "voicemeeter", false),
                ("VB-Audio Hi-Fi Cable", "hifi", false),
                ("Something", "vb_audio", false),
            ]
        );
        assert_eq!(found.usable().count(), 2);
    }

    #[test]
    fn the_demo_pretends_vb_cable() {
        let found = demo();
        let cable = found.vb_cable.as_ref().unwrap();
        assert!(cable.complete());
        assert_eq!(cable.playback.as_ref().unwrap().id, "demo-out-cable");
        assert_eq!(found.usable().count(), 1);
    }
}
