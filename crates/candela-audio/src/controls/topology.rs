//! Windows: the controls in Core Audio's DeviceTopology.
//!
//! Each active endpoint (a playback or capture device in Windows' Sound settings)
//! has a topology with one connector, plugged into a connector of its adapter:
//! here the kernel-streaming filter of a USB audio function (`\\?\USB#VID_…`;
//! onboard sound, HDMI and Bluetooth have other paths and are left out). From that
//! jack the walk goes through the adapter's parts both ways (`EnumPartsIncoming`,
//! `EnumPartsOutgoing`), notes the links and connectors, and collects the parts
//! that answer `IAudioVolumeLevel`, `IAudioMute` and `IAudioAutoGainControl`, with
//! their names and types. Which path each part is on, and what feeds it, comes
//! from the links (`walk.rs`): the sidetone is a part that only the mic feeds, on
//! the way to the headphones.
//!
//! Whether it is a headset is the endpoints' form factor, which Windows' USB
//! audio driver takes from the terminal types the device reports: an endpoint of
//! the form factor Headset (a terminal of type 0x0402). Looking for the devices
//! without their controls ([`System::find`]) reads only the endpoints' properties.
//!
//! The adapter's container id (from the device tree, `cfgmgr32`) tells which USB
//! device it is; a HID interface of the same device has the same one. The USB
//! device's own instance id (the parent of the audio interface's node) is its
//! place, which the service matches to the USB device list, and names its serial
//! number when it has one. Nothing is
//! kept between calls: a control is found again by its endpoint and the part's
//! local id each time. Reads are plain property reads; the only writes are
//! `SetLevelUniform`, `SetMute` and `SetEnabled` on the control the user set.

use super::walk::{self, End, Graph, Which};
use super::{Control, Flow, Function, Kind, Link, Range, Reading, System};
use crate::backend::wasapi::{Com, device_id, device_name, take_pwstr};
use std::collections::VecDeque;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, CM_Get_Device_Interface_PropertyW, CM_Get_Parent,
    CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS, MAX_DEVICE_ID_LEN,
};
use windows::Win32::Devices::FunctionDiscovery::{PKEY_Device_ContainerId, PKEY_DeviceInterface_FriendlyName};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_ContainerId, DEVPKEY_Device_InstanceId, DEVPROP_TYPE_GUID, DEVPROP_TYPE_STRING, DEVPROPTYPE,
};
use windows::Win32::Foundation::{E_POINTER, PROPERTYKEY};
use windows::Win32::Media::Audio::{
    Connector, DEVICE_STATE_ACTIVE, PKEY_AudioEndpoint_FormFactor, IAudioAutoGainControl, IAudioMute, IAudioVolumeLevel, IConnector,
    IDeviceTopology, IMMDevice, IMMDeviceEnumerator, IMMEndpoint, IPart, In, MMDeviceEnumerator, Subunit, eAll,
    eCapture, eRender,
};
use windows::Win32::Media::KernelStreaming::{
    KSNODETYPE_AGC, KSNODETYPE_LOUDNESS, KSNODETYPE_MUTE, KSNODETYPE_MUX, KSNODETYPE_SUM, KSNODETYPE_SUPERMIX,
    KSNODETYPE_TONE, KSNODETYPE_VOLUME,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, STGM_READ};
use windows::core::{GUID, HSTRING, Interface, PCWSTR};

/// The most parts one adapter's walk visits, and the most links one part lists,
/// channels one level has and control interfaces one part has: far more than a
/// headset has; they only bound a topology that makes no sense.
const MAX_PARTS: usize = 256;
const MAX_LINKS: u32 = 64;
const MAX_CHANNELS: u32 = 16;
const MAX_INTERFACES: u32 = 16;

/// Core Audio's DeviceTopology. Every call sets up COM on its thread (the
/// multithreaded apartment) for its own length.
pub(super) struct Topology;

impl System for Topology {
    fn find(&mut self) -> Result<Vec<Function>, String> {
        let _com = Com::init();
        find()
    }

    fn list(&mut self) -> Result<Vec<Function>, String> {
        let _com = Com::init();
        list()
    }

    fn read(&mut self, id: &str) -> Result<Reading, String> {
        let _com = Com::init();
        let (part, which) = resolve(id)?;
        read_part(&part, which).map_err(|e| e.message())
    }

    fn write(&mut self, id: &str, value: Reading) -> Result<(), String> {
        let _com = Com::init();
        let (part, which) = resolve(id)?;
        write_part(&part, which, value)
    }

    fn link_of_hid(&mut self, path: &str) -> Option<Link> {
        container_of(path)
    }
}

/// The form factor Headset (`EndpointFormFactor`).
const FORM_HEADSET: u32 = 5;

/// An endpoint's device path (`{1}.USB\VID_1038&PID_12AD&MI_00\…`): the property
/// `{b3f8fa53-0004-438e-9003-51a46e139bfc},2` of its property store.
const DEVICE_PATH: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
    pid: 2,
};

/// What an endpoint's properties say, read without activating anything.
#[derive(Clone)]
struct Said {
    id: String,
    name: String,
    flow: Flow,
    /// Its device path without the `{1}.` in front: `USB\VID_…&MI_00\…`, the
    /// audio interface's device instance.
    path: String,
    /// The instance id of the USB device that interface belongs to:
    /// `USB\VID_…&PID_…\<serial number or Windows' own id>`.
    usb: Option<String>,
    /// The adapter's name: "Corsair VOID ELITE Wireless Gaming Dongle".
    device: String,
    container: Option<Link>,
    form: Option<u32>,
}

/// The properties of `device`, if it is an active endpoint on USB.
fn said(device: &IMMDevice) -> Option<Said> {
    let id = device_id(device)?;
    let name = device_name(device).unwrap_or_default();
    // SAFETY: COM calls on valid interfaces; the property values free themselves.
    unsafe {
        let flow = device.cast::<IMMEndpoint>().ok()?.GetDataFlow().ok()?;
        let flow = if flow == eRender {
            Flow::Playback
        } else if flow == eCapture {
            Flow::Capture
        } else {
            return None;
        };
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let property = |key: &PROPERTYKEY| {
            let value = store.GetValue(key).ok()?;
            Some(value.to_string()).filter(|s| !s.trim().is_empty())
        };
        let path = walk::without_index(&property(&DEVICE_PATH)?).to_string();
        let form = property(&PKEY_AudioEndpoint_FormFactor).and_then(|f| f.trim().parse().ok());
        tracing::debug!("endpoint {name:?} ({flow:?}): {path:?}, form factor {form:?}");
        if !walk::on_usb(&path) {
            return None;
        }
        let device_name = property(&PKEY_DeviceInterface_FriendlyName).unwrap_or_else(|| walk::device_part(&name).to_owned());
        let container = property(&PKEY_Device_ContainerId).and_then(|c| Link::container(&c));
        let usb = usb_device_of(&path);
        tracing::debug!("endpoint {name:?}: its USB device is {usb:?}");
        Some(Said { id, name, flow, path, usb, device: device_name, container, form })
    }
}

/// The USB audio devices from their endpoints' properties alone, grouped by
/// container: what [`System::find`] tells.
fn find() -> Result<Vec<Function>, String> {
    let enumerator = enumerator()?;
    // SAFETY: COM calls on valid interfaces.
    let all = unsafe { enumerator.EnumAudioEndpoints(eAll, DEVICE_STATE_ACTIVE) }
        .map_err(|e| format!("listing Windows' sound devices: {e}"))?;
    // SAFETY: as above.
    let count = unsafe { all.GetCount() }.map_err(|e| format!("listing Windows' sound devices: {e}"))?;
    let mut out: Vec<Function> = Vec::new();
    for i in 0..count {
        // SAFETY: as above, with an index below the count.
        let Ok(device) = (unsafe { all.Item(i) }) else { continue };
        let Some(e) = said(&device) else { continue };
        let Some(link) = e.container.clone() else {
            tracing::debug!("{:?}: no container id; left out", e.name);
            continue;
        };
        let f = match out.iter().position(|f| f.link == link) {
            Some(at) => &mut out[at],
            None => {
                out.push(function_of(&e, link));
                out.last_mut().expect("just pushed")
            }
        };
        note(f, &e);
    }
    Ok(out)
}

/// A function of one endpoint's device, without its controls.
fn function_of(e: &Said, link: Link) -> Function {
    let key = match &link {
        Link::Container(id) => id.clone(),
        Link::Usb(path) => path.display().to_string(),
    };
    Function {
        link,
        key,
        name: e.device.clone(),
        ids: walk::usb_ids(&e.path),
        serial: e.usb.as_deref().and_then(walk::serial_in),
        place: e.usb.clone().unwrap_or_else(|| e.path.clone()),
        headset: false,
        playback: false,
        capture: false,
        controls: Vec::new(),
    }
}

/// What one more endpoint of a function tells about it.
fn note(f: &mut Function, e: &Said) {
    f.playback |= e.flow == Flow::Playback;
    f.capture |= e.flow == Flow::Capture;
    f.headset |= e.form == Some(FORM_HEADSET);
    f.ids = f.ids.or(walk::usb_ids(&e.path));
}

/// An active endpoint on a USB adapter.
struct Endpoint {
    id: String,
    /// "Headset Earphone (Corsair VOID ELITE Wireless Gaming Dongle)".
    name: String,
    /// The adapter's name: "Corsair VOID ELITE Wireless Gaming Dongle".
    device: String,
    flow: Flow,
    /// The adapter's path: its kernel-streaming filter (`\\?\USB#VID_…`).
    adapter: String,
    /// The adapter's connector the endpoint is plugged into.
    jack: IPart,
    /// The container id in the endpoint's own properties, if there is one.
    container: Option<Link>,
    /// What its properties say.
    said: Said,
}

/// One USB adapter (the filter of a USB audio function) and what the walks from
/// its endpoints found.
struct Adapter {
    path: String,
    link: Link,
    name: String,
    ids: Option<(u16, u16)>,
    /// Its endpoints: id, name, flow.
    endpoints: Vec<(String, String, Flow)>,
    /// What the first endpoint's properties say, for the function.
    said: Said,
    graph: Graph,
    /// The parts found, by local id, in the order found.
    parts: Vec<(u32, IPart)>,
}

fn enumerator() -> Result<IMMDeviceEnumerator, String> {
    // SAFETY: creates COM's endpoint enumerator in this thread's apartment.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(|e| format!("Windows' sound devices: {e}"))
}

/// The USB audio devices and their controls: every active endpoint on a USB
/// adapter, the walk through each adapter, the adapters grouped by USB device.
fn list() -> Result<Vec<Function>, String> {
    let enumerator = enumerator()?;
    // SAFETY: COM calls on valid interfaces.
    let all = unsafe { enumerator.EnumAudioEndpoints(eAll, DEVICE_STATE_ACTIVE) }
        .map_err(|e| format!("listing Windows' sound devices: {e}"))?;
    // SAFETY: as above.
    let count = unsafe { all.GetCount() }.map_err(|e| format!("listing Windows' sound devices: {e}"))?;
    let mut adapters: Vec<Adapter> = Vec::new();
    for i in 0..count {
        // SAFETY: as above, with an index below the count.
        let Ok(device) = (unsafe { all.Item(i) }) else { continue };
        let Some(e) = endpoint(&device) else { continue };
        let at = match adapters.iter().position(|a| a.path == e.adapter) {
            Some(at) => at,
            None => {
                let Some(link) = container_of(&e.adapter).or(e.container.clone()) else {
                    tracing::debug!("{:?}: no container id for {:?}; left out", e.name, e.adapter);
                    continue;
                };
                adapters.push(Adapter {
                    ids: walk::usb_ids(&e.adapter),
                    path: e.adapter.clone(),
                    link,
                    name: e.device.clone(),
                    endpoints: Vec::new(),
                    said: e.said.clone(),
                    graph: Graph::default(),
                    parts: Vec::new(),
                });
                adapters.len() - 1
            }
        };
        let a = &mut adapters[at];
        let before = a.parts.len();
        a.walk(&e.jack);
        tracing::debug!(
            "{:?}: the walk from {:?} ({:?}, form factor {:?}) found {:?} parts more, {:?} in all, on {:?}",
            a.name,
            e.name,
            e.flow,
            e.said.form,
            a.parts.len() - before,
            a.parts.len(),
            a.path
        );
        a.endpoints.push((e.id, e.name, e.flow));
        let form = e.said.form;
        a.said.form = a.said.form.filter(|f| *f == FORM_HEADSET).or(form);
    }
    let mut functions: Vec<Function> = Vec::new();
    for a in &adapters {
        let controls = a.controls();
        let at = match functions.iter().position(|f| f.link == a.link) {
            Some(at) => at,
            None => {
                functions.push(Function { name: a.name.clone(), ..function_of(&a.said, a.link.clone()) });
                functions.len() - 1
            }
        };
        let f = &mut functions[at];
        f.playback |= a.endpoints.iter().any(|(_, _, flow)| *flow == Flow::Playback);
        f.capture |= a.endpoints.iter().any(|(_, _, flow)| *flow == Flow::Capture);
        f.headset |= a.said.form == Some(FORM_HEADSET);
        f.ids = f.ids.or(a.ids);
        f.controls.extend(controls);
    }
    for f in &mut functions {
        f.controls.sort_by_key(walk::unnamed);
    }
    Ok(functions)
}

/// `device`, if it is an endpoint on a USB adapter, with the jack its topology
/// is plugged into.
fn endpoint(device: &IMMDevice) -> Option<Endpoint> {
    let said = said(device)?;
    // SAFETY: COM calls on valid interfaces; the strings COM hands out are freed
    // by take_pwstr.
    unsafe {
        let topology: IDeviceTopology = device.Activate(CLSCTX_ALL, None).ok()?;
        let plug = topology.GetConnector(0).ok()?;
        if !plug.IsConnected().ok()?.as_bool() {
            return None;
        }
        // (`{2}.\\?\usb#vid_…`: the path alone is the adapter's device interface.)
        let adapter = walk::without_index(&take_pwstr(plug.GetDeviceIdConnectedTo().ok()?)?).to_string();
        if !walk::on_usb(&adapter) {
            tracing::debug!("{:?}: its adapter {adapter:?} isn't on USB; left out", said.name);
            return None;
        }
        let jack: IPart = plug.GetConnectedTo().ok()?.cast().ok()?;
        Some(Endpoint {
            id: said.id.clone(),
            name: said.name.clone(),
            device: said.device.clone(),
            flow: said.flow,
            adapter,
            jack,
            container: said.container.clone(),
            said,
        })
    }
}


impl Adapter {
    /// Walks the adapter's parts from a jack, both ways, noting each link and
    /// connector.
    fn walk(&mut self, jack: &IPart) {
        let mut todo = VecDeque::from([jack.clone()]);
        while let Some(part) = todo.pop_front() {
            // SAFETY: COM calls on valid interfaces.
            let Ok(local) = (unsafe { part.GetLocalId() }) else { continue };
            if self.parts.iter().any(|(id, _)| *id == local) {
                continue;
            }
            if self.parts.len() >= MAX_PARTS {
                tracing::debug!("{:?}: more than {MAX_PARTS} parts; the walk stops", self.name);
                break;
            }
            // SAFETY: as above.
            if unsafe { part.GetPartType() }.ok() == Some(Connector)
                && let Ok(c) = part.cast::<IConnector>()
            {
                self.graph.end(local, connector_end(&c));
            }
            for (next, downstream) in neighbours(&part) {
                // SAFETY: as above.
                let Ok(n) = (unsafe { next.GetLocalId() }) else { continue };
                if downstream {
                    self.graph.link(local, n);
                } else {
                    self.graph.link(n, local);
                }
                todo.push_back(next);
            }
            self.parts.push((local, part));
        }
    }

    /// The controls of the parts found, each with the path it is on and what feeds
    /// it, read once.
    fn controls(&self) -> Vec<Control> {
        let mut out = Vec::new();
        for (local, part) in &self.parts {
            // SAFETY: COM calls on valid interfaces.
            if unsafe { part.GetPartType() }.ok() != Some(Subunit) {
                continue;
            }
            let interfaces = interfaces(part);
            if interfaces.is_empty() {
                continue;
            }
            // SAFETY: as above.
            let kind = unsafe { part.GetSubType() }.map_or_else(|_| "subunit".to_string(), |g| node_type(&g));
            let name = part_name(part).unwrap_or_else(|| kind.clone());
            let place = self.graph.place(*local);
            tracing::debug!(
                "{:?}: part {local:#x} {name:?} ({kind:?}) answers {interfaces:?}, on {place:?}",
                self.name
            );
            let Some((flow, feed)) = place else { continue };
            // A control is found again through an endpoint of its own path (any of
            // the adapter's would do).
            let endpoint = self
                .endpoints
                .iter()
                .find(|(_, _, f)| *f == flow)
                .or(self.endpoints.first());
            let Some((endpoint, endpoint_name, _)) = endpoint else { continue };
            for which in interfaces {
                let (kind_of, value) = match which {
                    Which::Volume => {
                        let Some(range) = level_range(part) else { continue };
                        (Kind::Level(range), read_part(part, which).ok())
                    }
                    Which::Mute => (Kind::Mute, read_part(part, which).ok()),
                    Which::Agc => (Kind::Agc, read_part(part, which).ok()),
                };
                out.push(Control {
                    id: walk::control_id(endpoint, *local, which),
                    endpoint: endpoint_name.clone(),
                    flow,
                    name: name.clone(),
                    part: kind.clone(),
                    kind: kind_of,
                    feed,
                    value,
                });
            }
        }
        out
    }
}

/// What a connector is to its adapter (see [`walk::end_of`]): its type, the way
/// sound flows through it, and whether it is linked to another filter.
fn connector_end(c: &IConnector) -> End {
    // SAFETY: COM calls on a valid interface; the string is freed by take_pwstr.
    unsafe {
        let kind = c.GetType().map_or(0, |t| t.0);
        let inflow = c.GetDataFlow().is_ok_and(|f| f == In);
        let bridged = c.IsConnected().is_ok_and(|b| b.as_bool())
            && c.GetDeviceIdConnectedTo()
                .ok()
                .and_then(take_pwstr)
                .is_some_and(|id| walk::without_index(&id).starts_with(r"\\?\"));
        walk::end_of(kind, inflow, bridged)
    }
}

/// A part's neighbours: those one link downstream (`true`) and upstream (`false`).
fn neighbours(part: &IPart) -> Vec<(IPart, bool)> {
    let mut out = Vec::new();
    // SAFETY: COM calls on valid interfaces; a part with no links one way answers
    // with an error, which is skipped.
    unsafe {
        for (list, downstream) in [(part.EnumPartsOutgoing(), true), (part.EnumPartsIncoming(), false)] {
            let Ok(list) = list else { continue };
            for i in 0..list.GetCount().unwrap_or(0).min(MAX_LINKS) {
                if let Ok(next) = list.GetPart(i) {
                    out.push((next, downstream));
                }
            }
        }
    }
    out
}

/// The control interfaces of a part that Candela shows.
fn interfaces(part: &IPart) -> Vec<Which> {
    let mut out = Vec::new();
    // SAFETY: COM calls on valid interfaces.
    unsafe {
        for i in 0..part.GetControlInterfaceCount().unwrap_or(0).min(MAX_INTERFACES) {
            let Ok(iid) = part.GetControlInterface(i).and_then(|c| c.GetIID()) else { continue };
            let which = if iid == IAudioVolumeLevel::IID {
                Which::Volume
            } else if iid == IAudioMute::IID {
                Which::Mute
            } else if iid == IAudioAutoGainControl::IID {
                Which::Agc
            } else {
                continue;
            };
            if !out.contains(&which) {
                out.push(which);
            }
        }
    }
    out
}

/// A part's name as the driver gives it.
fn part_name(part: &IPart) -> Option<String> {
    // SAFETY: a COM call on a valid interface; the string is freed by take_pwstr.
    let name = take_pwstr(unsafe { part.GetName() }.ok()?)?;
    Some(name.trim().to_string()).filter(|n| !n.is_empty())
}

/// What kind of part a subunit is, from its kernel-streaming node type.
fn node_type(g: &GUID) -> String {
    let known = [
        (KSNODETYPE_VOLUME, "Volume"),
        (KSNODETYPE_MUTE, "Mute"),
        (KSNODETYPE_AGC, "AGC"),
        (KSNODETYPE_LOUDNESS, "Loudness"),
        (KSNODETYPE_TONE, "Tone"),
        (KSNODETYPE_SUM, "Sum"),
        (KSNODETYPE_SUPERMIX, "Supermix"),
        (KSNODETYPE_MUX, "Mux"),
    ];
    known
        .iter()
        .find(|(k, _)| k == g)
        .map_or_else(|| format!("node {g:?}"), |(_, n)| (*n).to_string())
}

/// Asks a part for one of its control interfaces.
fn activate<T: Interface>(part: &IPart) -> windows::core::Result<T> {
    let mut raw = std::ptr::null_mut();
    // SAFETY: Activate hands out an interface of the type asked for by its IID,
    // which is then ours.
    unsafe {
        part.Activate(CLSCTX_ALL.0, &T::IID, Some(&mut raw))?;
        if raw.is_null() {
            return Err(E_POINTER.into());
        }
        Ok(T::from_raw(raw))
    }
}

/// A level's range in decibels: what all its channels have, else the first
/// channel's.
fn level_range(part: &IPart) -> Option<Range> {
    let level = activate::<IAudioVolumeLevel>(part).ok()?;
    let mut ranges = Vec::new();
    // SAFETY: COM calls on a valid interface, with channels below its count.
    unsafe {
        for ch in 0..level.GetChannelCount().ok()?.min(MAX_CHANNELS) {
            let (mut min, mut max, mut step) = (0.0f32, 0.0f32, 0.0f32);
            level.GetLevelRange(ch, &mut min, &mut max, &mut step).ok()?;
            ranges.push((f64::from(min), f64::from(max), f64::from(step)));
        }
    }
    let first = *ranges.first()?;
    let common = ranges.iter().fold(first, |(lo, hi, st), &(min, max, step)| (lo.max(min), hi.min(max), st.max(step)));
    let (min, max, step) = if common.0 <= common.1 { common } else { first };
    Some(Range::Db { min, max, step })
}

fn read_part(part: &IPart, which: Which) -> windows::core::Result<Reading> {
    // SAFETY: COM calls on interfaces the part hands out.
    unsafe {
        Ok(match which {
            Which::Volume => Reading::Level(f64::from(activate::<IAudioVolumeLevel>(part)?.GetLevel(0)?)),
            Which::Mute => Reading::On(activate::<IAudioMute>(part)?.GetMute()?.as_bool()),
            Which::Agc => Reading::On(activate::<IAudioAutoGainControl>(part)?.GetEnabled()?.as_bool()),
        })
    }
}

/// The one write there is: a level (every channel the same), a mute, or the
/// automatic gain.
fn write_part(part: &IPart, which: Which, value: Reading) -> Result<(), String> {
    // SAFETY: COM calls on interfaces the part hands out; no event context.
    let done = unsafe {
        match (which, value) {
            (Which::Volume, Reading::Level(db)) => {
                activate::<IAudioVolumeLevel>(part).and_then(|l| l.SetLevelUniform(db as f32, None))
            }
            (Which::Mute, Reading::On(on)) => activate::<IAudioMute>(part).and_then(|m| m.SetMute(on, None)),
            (Which::Agc, Reading::On(on)) => activate::<IAudioAutoGainControl>(part).and_then(|a| a.SetEnabled(on, None)),
            _ => return Err(format!("a {which:?} control can't be set to {value:?}")),
        }
    };
    done.map_err(|e| e.message())
}

/// Finds a control again by its id: its endpoint (active), the adapter's part.
fn resolve(id: &str) -> Result<(IPart, Which), String> {
    let (endpoint, local, which) = walk::parse_id(id).ok_or_else(|| format!("not a control: {id}"))?;
    let enumerator = enumerator()?;
    let gone = |e: windows::core::Error| format!("the headset's control isn't there now ({})", e.message());
    // SAFETY: COM calls on valid interfaces.
    unsafe {
        let device = enumerator.GetDevice(&HSTRING::from(endpoint)).map_err(gone)?;
        if device.GetState().map_err(gone)? != DEVICE_STATE_ACTIVE {
            return Err("the headset isn't there now (is it plugged in?)".into());
        }
        let topology: IDeviceTopology = device.Activate(CLSCTX_ALL, None).map_err(gone)?;
        let jack: IPart = topology
            .GetConnector(0)
            .and_then(|c| c.GetConnectedTo())
            .and_then(|c| c.cast())
            .map_err(gone)?;
        let part = jack.GetTopologyObject().and_then(|t| t.GetPartById(local)).map_err(gone)?;
        Ok((part, which))
    }
}

/// The instance id of the USB device that device instance `instance` belongs to:
/// itself, or the first node above it that isn't one of a composite device's
/// interfaces (`&MI_`). `None` when a node on the way isn't on USB.
fn usb_device_of(instance: &str) -> Option<String> {
    let id = HSTRING::from(instance);
    let mut node = 0u32;
    // SAFETY: the id is nul-terminated (HSTRING); each buffer is passed with its
    // length, and is one longer than the longest id, so it ends with a nul.
    unsafe {
        if CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        // A USB device, its interfaces and perhaps an interface's own child: never deeper.
        for _ in 0..4 {
            let mut buffer = [0u16; MAX_DEVICE_ID_LEN as usize + 1];
            if CM_Get_Device_IDW(node, &mut buffer, 0) != CR_SUCCESS {
                return None;
            }
            let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
            let text = String::from_utf16_lossy(&buffer[..end]);
            if !walk::on_usb(&text) {
                return None;
            }
            if !text.to_ascii_uppercase().contains("&MI_") {
                return Some(text);
            }
            let mut parent = 0u32;
            if CM_Get_Parent(&mut parent, node, 0) != CR_SUCCESS {
                return None;
            }
            node = parent;
        }
    }
    None
}

/// The container id of the device a device interface (an adapter's filter, a HID
/// interface) belongs to, from the device tree: the interface's device instance,
/// its node, the node's container.
fn container_of(path: &str) -> Option<Link> {
    let path = HSTRING::from(path);
    let mut kind = DEVPROPTYPE(0);
    let mut instance = [0u16; MAX_DEVICE_ID_LEN as usize + 1];
    let mut size = std::mem::size_of_val(&instance) as u32;
    // SAFETY: every buffer is as large as the size passed with it; the instance id
    // comes back nul-terminated (the buffer is one longer than the longest id).
    unsafe {
        let r = CM_Get_Device_Interface_PropertyW(
            &path,
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            Some(instance.as_mut_ptr().cast()),
            &mut size,
            0,
        );
        if r != CR_SUCCESS || kind != DEVPROP_TYPE_STRING {
            return None;
        }
        let mut node = 0u32;
        if CM_Locate_DevNodeW(&mut node, PCWSTR(instance.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        let mut guid = GUID::zeroed();
        let mut size = std::mem::size_of::<GUID>() as u32;
        let r = CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_ContainerId,
            &mut kind,
            Some(std::ptr::addr_of_mut!(guid).cast()),
            &mut size,
            0,
        );
        if r != CR_SUCCESS || kind != DEVPROP_TYPE_GUID {
            return None;
        }
        Link::container(&format!("{guid:?}"))
    }
}
