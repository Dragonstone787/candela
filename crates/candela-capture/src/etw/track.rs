//! Following Windows' USB trace: which handle is which device, and the selected
//! devices' transfers as [`UsbEvent`]s.
//!
//! - UCX names the controllers (with their PCI location), the devices (handle,
//!   controller, port path) and the endpoints (handle, address, type), first in a
//!   rundown of what is connected, then as they come and go.
//! - USBHUB3 describes each device: ids, descriptors, port path and its
//!   controller's PCI location, again first in a rundown, then when one is
//!   plugged in.
//! - Joining the two on the controller and the port path finds the handles of the
//!   devices the user selected ([`Tracker::select`]), as listed by nusb (ids,
//!   ports, the controller's PCI place in its location path).
//! - A transfer event names its device by handle. Any other device's is dropped
//!   before more than that handle is read, and counted; the selected devices'
//!   completions become a request and its completion, with the data Windows
//!   logged (the first 4 KB).
//! - Events are read with Windows' own layout (TDH); a transfer event it can't
//!   read, or a completion whose data it misses, is read again with the built-in
//!   one ([`Layouts`]).
//! - Windows may log one completion twice: without its data and with it, or with
//!   part of it and with up to 4 KB. Two different events for the same URB and IRP,
//!   with the same outcome, within [`PAIR_US`] and no new request of that URB in
//!   between, are one transfer, kept with the most data either had; a completion
//!   that may still get such a second event is held that long.
//! - What came is counted per kind of event (with data or without, which layout
//!   read it): the capture's summary of the tracing ([`Tracker::summary`]) and
//!   `candela probe capture` show it.

use super::schema::{Decoded, Layouts, Source, Tail};
use super::{HUB3, UCX, event_name, hub3, provider_name, ucx};
use crate::event::{Phase, Status, Transfer, UsbEvent};
use crate::format::{EtwEvent, EtwProvider, EtwSummary, count_of, thousands, without_data_text};
use crate::usb;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// One event as the trace hands it over, borrowed for the call.
#[derive(Clone, Copy, Debug)]
pub struct Raw<'a> {
    pub provider: u128,
    pub id: u16,
    pub version: u8,
    /// Microseconds since the Unix epoch.
    pub ts_us: i64,
    /// Pointer size of the event: 4 or 8.
    pub pointer: usize,
    pub payload: &'a [u8],
}

/// A USB controller's place on the PCI bus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Pci {
    pub bus: u32,
    pub device: u32,
    pub function: u32,
}

impl Pci {
    /// `"00:14.0"`, as Device Manager's location shows it.
    pub fn text(&self) -> String {
        format!("{:02x}:{:02x}.{}", self.bus, self.device, self.function)
    }
}

/// A device as UCX knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct UcxDevice {
    controller: u64,
    port_path: Vec<u32>,
    speed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Endpoint {
    device: u64,
    address: u8,
    attributes: u8,
}

/// A device as the hub driver describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HubDevice {
    pub handle: u64,
    pub vid: u16,
    pub pid: u16,
    /// Windows' name for it ("USB Input Device").
    pub description: String,
    /// Port numbers from the root hub down.
    pub port_path: Vec<u32>,
    /// Its controller's PCI location.
    pub pci: Option<Pci>,
    /// Its device descriptor, rebuilt from the event's fields.
    pub device_descriptor: Vec<u8>,
    pub configuration: Vec<u8>,
}

/// A selected device, to be found in the trace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Want {
    pub vid: u16,
    pub pid: u16,
    /// Port numbers from the root hub down (nusb's port chain).
    pub ports: Vec<u8>,
    /// The PCI device and function of its controller, from its location path.
    pub pci: Option<(u32, u32)>,
    /// Where its transfers go in the capture.
    pub bus: u16,
    pub address: u16,
    /// What notes call it.
    pub name: String,
}

/// The PCI device and function in a Windows location path
/// (`"PCIROOT(0)#PCI(1400)#USBROOT(0)"`: the last `PCI(DDFF)`, in hex).
pub fn location_pci(bus: &str) -> Option<(u32, u32)> {
    let at = bus.rfind("PCI(")?;
    let rest = &bus[at + 4..];
    let hex = &rest[..rest.find(')')?];
    if hex.len() != 4 {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some((n >> 8, n & 0xFF))
}

/// The selected devices as the trace is searched for them, each with its place
/// in the capture: a bus number per controller (from 1, in the order they come)
/// and the device's address.
pub fn wants(targets: &[crate::devices::UsbDevice]) -> Vec<Want> {
    let mut buses: Vec<&str> = Vec::new();
    targets
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let bus = match buses.iter().position(|b| *b == t.bus) {
                Some(n) => n + 1,
                None => {
                    buses.push(&t.bus);
                    buses.len()
                }
            };
            Want {
                vid: t.vid,
                pid: t.pid,
                ports: t.ports.clone(),
                pci: location_pci(&t.bus),
                bus: bus as u16,
                address: if t.address != 0 {
                    u16::from(t.address)
                } else {
                    200 + i as u16
                },
                name: t
                    .product
                    .clone()
                    .filter(|p| !p.is_empty())
                    .unwrap_or_else(|| format!("{:04x}:{:04x}", t.vid, t.pid)),
            }
        })
        .collect()
}

/// Where a selected device was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub hub: HubDevice,
    /// UCX's handles for it (one, normally).
    pub handles: Vec<u64>,
}

/// Where a selected device sits, once found.
#[derive(Clone, Debug, Default)]
struct Place {
    pci: Option<Pci>,
    port_path: Vec<u32>,
    /// From its configuration descriptor: address and attributes.
    endpoints: Vec<(u8, u8)>,
}

/// A transfer on its way, until its completion comes.
#[derive(Clone, Copy, Debug)]
struct Start {
    ts_us: i64,
    target: usize,
    function: u16,
    flags: u32,
    length: u32,
    setup: [u8; 8],
}

/// Transfers waiting for their completion, at most; beyond, the oldest are
/// forgotten.
const MAX_STARTS: usize = 4096;
/// Notes, at most.
const MAX_NOTES: usize = 20;
/// Two events Windows logs for one completion are at most this far apart (in
/// microseconds): both are written as the URB completes.
pub const PAIR_US: i64 = 1_000;
/// The most data Windows logs of one transfer (FullDataBusTrace).
pub const LOGGED_MAX: usize = 4096;
/// Completions held for a second event, at most.
const MAX_HELD: usize = 1024;
/// Completions remembered to recognise a second event of theirs, at most.
const MAX_RECENT: usize = 4096;

/// Events of one kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    pub count: u64,
    /// Of them, transfers of devices that weren't selected (a capture): only
    /// counted, not even their size.
    pub others: u64,
    /// The payload sizes of the rest, in bytes: their sum, smallest and largest.
    pub bytes: u64,
    pub min: u32,
    pub max: u32,
    /// Completions whose transfer moved data: with that data, and without it.
    pub with_data: u64,
    pub without_data: u64,
    /// Read with the built-in layout because Windows' own didn't fit.
    pub fallback: u64,
    pub unreadable: u64,
    /// Completions that said Windows logged their data (or named no length),
    /// which neither layout could read.
    pub data_unread: u64,
    /// Where its layout came from.
    pub source: Source,
}

impl Counted {
    /// The events whose size was counted.
    pub fn sized(&self) -> u64 {
        self.count.saturating_sub(self.others)
    }
}

/// One device's transfers, counted (the probe).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DeviceCount {
    pub transfers: u64,
    pub with_data: u64,
    pub data_bytes: u64,
    /// Moved data, but none of it came.
    pub without_data: u64,
    /// Longer than what Windows logged.
    pub cut: u64,
    /// On endpoints Windows didn't name.
    pub unnamed_endpoint: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// By provider, event id and version.
    pub events: BTreeMap<(u128, u16, u8), Counted>,
    /// Completed transfers: the selected devices' (a capture), every device's
    /// (counting).
    pub transfers: u64,
    /// Of them, the ones that moved data: with that data, and without it.
    pub with_data: u64,
    pub without_data: u64,
    pub data_bytes: u64,
    /// Of those without data, the ones whose buffer was an MDL only.
    pub mdl_only: u64,
    /// Transfers longer than what Windows logged (its first 4 KB, or less).
    pub cut: u64,
    /// Second events for a completion already taken, merged into it.
    pub merged: u64,
    /// Transfers on endpoints Windows didn't name, left out.
    pub unnamed_endpoint: u64,
    /// Events whose fields couldn't be read.
    pub unreadable: u64,
    /// Events read with the built-in layout because Windows' didn't fit.
    pub fallback: u64,
    /// By UCX device handle (counting mode only).
    pub devices: BTreeMap<u64, DeviceCount>,
}

/// What identifies one completion: two events of it agree on all of this but
/// the event and how much data they carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tag {
    event: u16,
    ts_us: i64,
    device: u64,
    urb: u64,
    irp: u64,
    function: u16,
    /// `TransferBufferLength`: what was transferred.
    length: u32,
    status: Status,
    /// How many bytes of the data Windows logged.
    logged: usize,
}

impl Tag {
    /// Whether `o` is another event of the same completion: a different event
    /// (Windows doesn't log one twice for a completion) for the same URB and IRP,
    /// with the same outcome, at nearly the same time.
    fn twin(&self, o: &Tag) -> bool {
        self.event != o.event
            && (self.device, self.urb, self.irp, self.function, self.length, self.status)
                == (o.device, o.urb, o.irp, o.function, o.length, o.status)
            && (self.ts_us - o.ts_us).abs() <= PAIR_US
    }
}

/// A transfer's completion, until it is taken.
#[derive(Clone, Debug)]
struct Completion {
    tag: Tag,
    target: Option<usize>,
    flags: u32,
    setup: [u8; 8],
    /// `fid_PipeHandle`, `fid_URB_PipeHandle`.
    pipes: [u64; 2],
    /// The data Windows logged (a capture; counting keeps none).
    data: Vec<u8>,
    /// The URB's buffer was an MDL only (no address of its own).
    mdl_only: bool,
    start: Option<Start>,
}

impl Completion {
    /// Whether it has all Windows logs of its data, so no second event can add
    /// any.
    fn whole(&self) -> bool {
        self.tag.logged >= self.tag.length as usize || self.tag.logged >= LOGGED_MAX
    }
}

/// What a tracker does with transfers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Keep the selected devices' transfers; drop and count the rest.
    Capture,
    /// Keep nothing; count every device's transfers (`candela probe capture`).
    Count,
}

/// When the rundowns ended (event timestamps), once they did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rundown {
    pub ucx: Option<i64>,
    pub hub3: Option<i64>,
}

/// The state of one trace.
#[derive(Debug)]
pub struct Tracker {
    mode: Mode,
    controllers: HashMap<u64, Pci>,
    devices: HashMap<u64, UcxDevice>,
    /// By pipe handle and by endpoint handle.
    endpoints: HashMap<u64, Endpoint>,
    hubs: Vec<HubDevice>,
    wants: Vec<Want>,
    places: Vec<Option<Place>>,
    /// UCX device handle → selected device.
    picked: HashMap<u64, usize>,
    /// URB address → the transfer it carries.
    starts: HashMap<u64, Start>,
    order: VecDeque<u64>,
    /// Completions that may still get a second event, in the order they came.
    held: Vec<Completion>,
    /// The last completion taken of each URB, by device and URB.
    recent: HashMap<(u64, u64), Tag>,
    events: Vec<UsbEvent>,
    next_id: u64,
    others: Arc<AtomicU64>,
    pub stats: Stats,
    pub rundown: Rundown,
    notes: Vec<String>,
}

impl Tracker {
    /// `others` counts the transfers of devices that weren't selected.
    pub fn new(mode: Mode, others: Arc<AtomicU64>) -> Self {
        Self {
            mode,
            controllers: HashMap::new(),
            devices: HashMap::new(),
            endpoints: HashMap::new(),
            hubs: Vec::new(),
            wants: Vec::new(),
            places: Vec::new(),
            picked: HashMap::new(),
            starts: HashMap::new(),
            order: VecDeque::new(),
            held: Vec::new(),
            recent: HashMap::new(),
            events: Vec::new(),
            next_id: 1,
            others,
            stats: Stats::default(),
            rundown: Rundown::default(),
            notes: Vec::new(),
        }
    }

    /// Takes one event with its layouts (events with none are only counted).
    pub fn push(&mut self, ev: &Raw, layouts: Layouts) {
        let key = (ev.provider, ev.id, ev.version);
        let c = self.stats.events.entry(key).or_default();
        c.count += 1;
        c.source = layouts.source();
        // Completions whose second event can't come any more.
        self.flush(ev.ts_us.saturating_sub(PAIR_US));
        if ev.provider == UCX
            && let Some((_, tail)) = ucx::transfer_layout(ev.id)
        {
            self.transfer(ev, layouts, tail);
            return;
        }
        self.sized(key, ev.payload.len());
        match (ev.provider, ev.id) {
            (UCX, ucx::RUNDOWN_STOP) => {
                self.rundown.ucx.get_or_insert(ev.ts_us);
                return;
            }
            (HUB3, hub3::RUNDOWN_STOP) => {
                self.rundown.hub3.get_or_insert(ev.ts_us);
                return;
            }
            _ => {}
        }
        // The events that describe the USB tree (never a transfer's data); the
        // rest (isochronous transfers, state changes) are only counted.
        let describes = matches!(
            (ev.provider, ev.id),
            (
                UCX,
                ucx::CONTROLLER_RUNDOWN
                    | ucx::CONTROLLER_CREATE
                    | ucx::CONTROLLER_DELETE
                    | ucx::DEVICE_RUNDOWN
                    | ucx::DEVICE_CREATE
                    | ucx::DEVICE_DELETE
                    | ucx::ENDPOINT_RUNDOWN
                    | ucx::ENDPOINT_CREATE
                    | ucx::ENDPOINT_DELETE
            ) | (HUB3, hub3::DEVICE_RUNDOWN | hub3::DEVICE_READY)
        );
        let Some(first) = layouts.first().filter(|_| describes) else {
            return;
        };
        let d = match first.decode(ev.payload, ev.pointer) {
            Ok(d) => d,
            Err(_) => match layouts.fallback().map(|b| b.decode(ev.payload, ev.pointer)) {
                Some(Ok(d)) => {
                    self.fell_back(key);
                    d
                }
                _ => {
                    self.unreadable(key);
                    return;
                }
            },
        };
        match (ev.provider, ev.id) {
            (UCX, ucx::CONTROLLER_RUNDOWN | ucx::CONTROLLER_CREATE) => {
                if let Some(h) = d.int("fid_UcxController") {
                    self.controllers.insert(h, pci_of(&d));
                }
            }
            (UCX, ucx::CONTROLLER_DELETE) => {
                if let Some(h) = d.int("fid_UcxController") {
                    self.controllers.remove(&h);
                }
            }
            (UCX, ucx::DEVICE_RUNDOWN | ucx::DEVICE_CREATE) => {
                if let (Some(h), Some(controller)) =
                    (d.int("fid_UsbDevice"), d.int("fid_UcxController"))
                {
                    let port_path = port_path(&d, "PortPathDepth", "PortPath");
                    let speed = d.int("DeviceSpeed").unwrap_or(0) as u32;
                    self.devices.insert(
                        h,
                        UcxDevice {
                            controller,
                            port_path,
                            speed,
                        },
                    );
                }
            }
            (UCX, ucx::DEVICE_DELETE) => {
                if let Some(h) = d.int("fid_UsbDevice") {
                    self.forget(h);
                }
            }
            (UCX, ucx::ENDPOINT_RUNDOWN | ucx::ENDPOINT_CREATE) => {
                let (Some(device), Some(address), Some(attributes)) = (
                    d.int("fid_UsbDevice"),
                    d.int("fid_bEndpointAddress"),
                    d.int("fid_bmAttributes"),
                ) else {
                    return;
                };
                let e = Endpoint {
                    device,
                    address: address as u8,
                    attributes: attributes as u8,
                };
                for key in [d.int("fid_PipeHandle"), d.int("fid_Endpoint")]
                    .into_iter()
                    .flatten()
                    .filter(|&k| k != 0)
                {
                    self.endpoints.insert(key, e);
                }
            }
            (UCX, ucx::ENDPOINT_DELETE) => {
                for key in [d.int("fid_PipeHandle"), d.int("fid_Endpoint")]
                    .into_iter()
                    .flatten()
                {
                    self.endpoints.remove(&key);
                }
            }
            (HUB3, hub3::DEVICE_RUNDOWN | hub3::DEVICE_READY) => {
                let Some(h) = hub_device(&d) else {
                    return;
                };
                // The same device described again, or another one now at its
                // place (a place is only known with a port path).
                self.hubs.retain(|o| {
                    o.handle != h.handle
                        && (h.port_path.is_empty()
                            || (o.pci, &o.port_path) != (h.pci, &h.port_path))
                });
                self.hubs.push(h.clone());
                if ev.id == hub3::DEVICE_READY && self.mode == Mode::Capture {
                    self.plugged_in(&h);
                }
            }
            _ => {}
        }
    }

    /// Counts an event's payload size.
    fn sized(&mut self, key: (u128, u16, u8), size: usize) {
        let c = self.stats.events.entry(key).or_default();
        let size = u32::try_from(size).unwrap_or(u32::MAX);
        c.min = if c.sized() <= 1 { size } else { c.min.min(size) };
        c.max = c.max.max(size);
        c.bytes += u64::from(size);
    }

    fn unreadable(&mut self, key: (u128, u16, u8)) {
        self.stats.unreadable += 1;
        self.stats.events.entry(key).or_default().unreadable += 1;
    }

    fn fell_back(&mut self, key: (u128, u16, u8)) {
        self.stats.fallback += 1;
        self.stats.events.entry(key).or_default().fallback += 1;
    }

    /// Whether both drivers have described what is connected.
    pub fn rundown_done(&self) -> bool {
        self.rundown.ucx.is_some() && self.rundown.hub3.is_some()
    }

    /// The devices the hub driver described.
    pub fn hubs(&self) -> &[HubDevice] {
        &self.hubs
    }

    /// UCX's devices: handle, controller's PCI location, port path, speed.
    pub fn ucx_devices(&self) -> Vec<(u64, Option<Pci>, Vec<u32>, u32)> {
        let mut v: Vec<_> = self
            .devices
            .iter()
            .map(|(h, d)| {
                (
                    *h,
                    self.controllers.get(&d.controller).copied(),
                    d.port_path.clone(),
                    d.speed,
                )
            })
            .collect();
        v.sort_by(|a, b| (a.1, &a.2).cmp(&(b.1, &b.2)));
        v
    }

    /// The controllers' PCI locations.
    pub fn controllers(&self) -> Vec<Pci> {
        let mut v: Vec<Pci> = self.controllers.values().copied().collect();
        v.sort();
        v.dedup();
        v
    }

    /// How many endpoints UCX named for this device.
    pub fn endpoint_count(&self, device: u64) -> usize {
        let mut seen: Vec<u8> = self
            .endpoints
            .values()
            .filter(|e| e.device == device)
            .map(|e| e.address)
            .collect();
        seen.sort_unstable();
        seen.dedup();
        seen.len()
    }

    /// Finds a selected device: by its ids, then its ports and its controller
    /// where more than one device has them; then UCX's handles for it.
    pub fn find(&self, want: &Want) -> Result<Found, String> {
        let name = if want.name.is_empty() {
            format!("{:04x}:{:04x}", want.vid, want.pid)
        } else {
            want.name.clone()
        };
        if self.hubs.is_empty() {
            return Err(format!(
                "Windows' USB tracing described no device, so {name} couldn't be found"
            ));
        }
        let mut c: Vec<&HubDevice> = self
            .hubs
            .iter()
            .filter(|h| (h.vid, h.pid) == (want.vid, want.pid))
            .collect();
        if c.is_empty() {
            return Err(format!(
                "Windows' USB tracing doesn't see {name}: it covers devices on USB 3 (xHCI) controllers, and this one may be on an older USB 2 controller"
            ));
        }
        if !want.ports.is_empty() {
            let by_port: Vec<&HubDevice> = c
                .iter()
                .copied()
                .filter(|h| same_ports(&h.port_path, &want.ports))
                .collect();
            if !by_port.is_empty() {
                c = by_port;
            }
        }
        if c.len() > 1
            && let Some((device, function)) = want.pci
        {
            let by_pci: Vec<&HubDevice> = c
                .iter()
                .copied()
                .filter(|h| h.pci.is_some_and(|p| (p.device, p.function) == (device, function)))
                .collect();
            if !by_pci.is_empty() {
                c = by_pci;
            }
        }
        let [hub] = c.as_slice() else {
            return Err(format!(
                "more than one {name} is connected and Windows' USB tracing can't tell which one was selected"
            ));
        };
        let handles = self.handles_of(hub);
        if handles.is_empty() {
            return Err(format!(
                "Windows' USB tracing names no handle for {name}, so its transfers can't be told apart"
            ));
        }
        Ok(Found {
            hub: (*hub).clone(),
            handles,
        })
    }

    /// UCX's handles for a device the hub driver described: the same handle, or
    /// the device at the same port path of the same controller.
    fn handles_of(&self, hub: &HubDevice) -> Vec<u64> {
        let mut out: Vec<u64> = Vec::new();
        if self.devices.contains_key(&hub.handle) {
            out.push(hub.handle);
        }
        let at_path: Vec<(u64, Option<Pci>)> = self
            .devices
            .iter()
            .filter(|(_, d)| !hub.port_path.is_empty() && d.port_path == hub.port_path)
            .map(|(h, d)| (*h, self.controllers.get(&d.controller).copied()))
            .collect();
        let same_controller: Vec<u64> = at_path
            .iter()
            .filter(|(_, p)| p.is_some() && *p == hub.pci)
            .map(|(h, _)| *h)
            .collect();
        if !same_controller.is_empty() {
            out.extend(same_controller);
        } else if let [(h, _)] = at_path.as_slice() {
            // Controllers not described: the port path alone, when only one
            // device has it.
            out.push(*h);
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Selects the devices to capture; an error names those that weren't found.
    pub fn select(&mut self, wants: Vec<Want>) -> Result<Vec<Found>, String> {
        let mut found = Vec::new();
        let mut problems = Vec::new();
        for w in &wants {
            match self.find(w) {
                Ok(f) => found.push(f),
                Err(e) => problems.push(e),
            }
        }
        if !problems.is_empty() {
            return Err(problems.join("; "));
        }
        self.picked.clear();
        self.places = found
            .iter()
            .map(|f| {
                Some(Place {
                    pci: f.hub.pci,
                    port_path: f.hub.port_path.clone(),
                    endpoints: endpoints_of(&f.hub.configuration),
                })
            })
            .collect();
        for (i, f) in found.iter().enumerate() {
            for h in &f.handles {
                self.picked.insert(*h, i);
            }
        }
        self.wants = wants;
        Ok(found)
    }

    /// A device was plugged in: a selected one coming back is captured again.
    fn plugged_in(&mut self, hub: &HubDevice) {
        let same: Vec<usize> = (0..self.wants.len())
            .filter(|&i| (self.wants[i].vid, self.wants[i].pid) == (hub.vid, hub.pid))
            .collect();
        if same.is_empty() {
            return;
        }
        let at_place = same.iter().copied().find(|&i| {
            self.places[i]
                .as_ref()
                .is_some_and(|p| p.port_path == hub.port_path && p.pci == hub.pci)
        });
        let twins = self
            .hubs
            .iter()
            .filter(|h| (h.vid, h.pid) == (hub.vid, hub.pid) && h.handle != hub.handle)
            .count();
        let i = match at_place {
            Some(i) => i,
            None => match same.as_slice() {
                [i] if twins == 0 && !self.picked.values().any(|v| v == i) => *i,
                _ => {
                    let note = format!(
                        "a device like {} was plugged in and wasn't captured: Candela can't tell whether it is the selected one",
                        self.wants[same[0]].name
                    );
                    self.note(note);
                    return;
                }
            },
        };
        let handles = self.handles_of(hub);
        if handles.is_empty() {
            return;
        }
        for h in handles {
            self.picked.insert(h, i);
        }
        self.places[i] = Some(Place {
            pci: hub.pci,
            port_path: hub.port_path.clone(),
            endpoints: endpoints_of(&hub.configuration),
        });
        let note = format!(
            "{} was plugged in again and is captured again",
            self.wants[i].name
        );
        self.note(note);
    }

    /// A device went away: its handle, endpoints and description.
    fn forget(&mut self, handle: u64) {
        if let Some(d) = self.devices.remove(&handle) {
            let pci = self.controllers.get(&d.controller).copied();
            self.hubs.retain(|h| {
                h.handle != handle && !(h.port_path == d.port_path && h.pci == pci && pci.is_some())
            });
        }
        self.endpoints.retain(|_, e| e.device != handle);
        self.picked.remove(&handle);
        self.recent.retain(|(device, _), _| *device != handle);
    }

    fn note(&mut self, note: String) {
        if !self.notes.contains(&note) && self.notes.len() < MAX_NOTES {
            self.notes.push(note);
        }
    }

    /// The events made since the last call.
    pub fn take_events(&mut self) -> Vec<UsbEvent> {
        std::mem::take(&mut self.events)
    }

    /// At the end: the completions still held, then control requests whose
    /// completion never came, as requests only (the capture keeps the OUT ones as
    /// incomplete).
    pub fn finish(&mut self) -> Vec<UsbEvent> {
        self.flush(i64::MAX);
        let mut left: Vec<Start> = self.starts.drain().map(|(_, s)| s).collect();
        self.order.clear();
        left.sort_by_key(|s| s.ts_us);
        for s in left {
            let Some(setup) = setup_packet(s.function, s.flags, s.setup, s.length) else {
                continue;
            };
            let (bus, address) = (self.wants[s.target].bus, self.wants[s.target].address);
            let id = self.id();
            self.events.push(UsbEvent {
                ts_us: s.ts_us,
                bus,
                address,
                endpoint: 0,
                transfer: Transfer::Control,
                phase: Phase::Submit,
                id,
                status: Status::Ok,
                setup: Some(setup),
                data: Vec::new(),
            });
        }
        self.take_events()
    }

    /// What the capture should say about how it went, but for the transfers that
    /// came without their data ([`Tracker::data_notes`]: the capture's summary of
    /// the tracing counts them, and its page says so from that).
    pub fn notes(&self) -> Vec<String> {
        let mut out = self.notes.clone();
        let s = &self.stats;
        if s.cut > 0 {
            out.push(format!(
                "{} transfers were longer than what Windows' USB tracing logged of them (at most their first 4 KB): only that part is in the capture",
                s.cut
            ));
        }
        if s.unnamed_endpoint > 0 {
            out.push(format!(
                "{} transfers on endpoints Windows didn't name were left out",
                s.unnamed_endpoint
            ));
        }
        if s.unreadable > 0 {
            out.push(format!("{} USB events couldn't be read", s.unreadable));
        }
        out
    }

    /// What to say about the transfers that came without their data, if any did.
    pub fn data_notes(&self) -> Vec<String> {
        let mut out = Vec::new();
        let s = &self.stats;
        if s.without_data > 0 {
            let events = self.completions_text();
            let came = if events.is_empty() {
                String::new()
            } else {
                format!(" (events that came: {events})")
            };
            let unread = self.data_unread();
            let why = if unread > 0 {
                format!(
                    "Windows' USB tracing sent data in {} that Candela couldn't read",
                    count_of(unread, "event", "events")
                )
            } else if s.with_data == 0 {
                "Windows' USB tracing logged each transfer but not its bytes".into()
            } else {
                "Windows' USB tracing didn't log their bytes".into()
            };
            out.push(format!(
                "{}: {why}{came}",
                without_data_text(s.with_data, s.without_data)
            ));
            if s.mdl_only > 0 {
                out.push(format!(
                    "{} of the transfers without data gave Windows their buffer as an MDL only",
                    thousands(s.mdl_only)
                ));
            }
        }
        out
    }

    /// Completions whose data Windows logged and nothing could read.
    pub fn data_unread(&self) -> u64 {
        self.stats.events.values().map(|c| c.data_unread).sum()
    }

    /// The selected devices' transfer completions that came (every device's when
    /// counting), in words: "21 (control transfer done) ×1,003".
    pub fn completions_text(&self) -> String {
        EtwSummary {
            events: self.etw_events(),
            ..Default::default()
        }
        .completions_text()
    }

    /// What came, per kind of event, as the capture's summary has it.
    fn etw_events(&self) -> Vec<EtwEvent> {
        self.stats
            .events
            .iter()
            .map(|(&(p, id, version), c)| EtwEvent {
                provider: provider_name(p).into(),
                id,
                version,
                what: event_name(p, id).into(),
                count: c.count,
                other_devices: c.others,
                min_bytes: c.min,
                max_bytes: c.max,
                with_data: c.with_data,
                without_data: c.without_data,
                layout: c.source.code().into(),
                builtin_fallback: c.fallback,
                unreadable: c.unreadable,
                data_unread: c.data_unread,
            })
            .collect()
    }

    /// The capture's summary of the tracing: `providers` as they were enabled,
    /// what came (counts only), the events and buffers Windows lost.
    pub fn summary(
        &self,
        providers: Vec<EtwProvider>,
        events_lost: u64,
        buffers_lost: u64,
    ) -> EtwSummary {
        let s = &self.stats;
        EtwSummary {
            providers,
            events: self.etw_events(),
            transfers: s.transfers,
            with_data: s.with_data,
            without_data: s.without_data,
            data_bytes: s.data_bytes,
            mdl_only: s.mdl_only,
            cut: s.cut,
            merged: s.merged,
            unnamed_endpoint: s.unnamed_endpoint,
            unreadable: s.unreadable,
            builtin_fallback: s.fallback,
            data_unread: self.data_unread(),
            layouts: Vec::new(),
            events_lost,
            buffers_lost,
            notes: [self.data_notes(), self.notes()].concat(),
        }
    }

    fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn transfer(&mut self, ev: &Raw, layouts: Layouts, tail: Tail) {
        let key = (ev.provider, ev.id, ev.version);
        // Privacy first: whose transfer it is, reading nothing past that.
        let Some(device) = device_of(ev, layouts) else {
            self.sized(key, ev.payload.len());
            self.unreadable(key);
            return;
        };
        let target = self.picked.get(&device).copied();
        if self.mode == Mode::Capture && target.is_none() {
            if tail != Tail::Start {
                self.others.fetch_add(1, Ordering::Relaxed);
            }
            self.stats.events.entry(key).or_default().others += 1;
            return;
        }
        self.sized(key, ev.payload.len());
        let Some((d, fallback)) = read_transfer(ev, layouts, tail) else {
            self.unreadable(key);
            return;
        };
        if fallback {
            self.fell_back(key);
        }
        let urb = d.int("fid_URB_Ptr").unwrap_or(0);
        let function = d.int("fid_URB_Hdr_Function").unwrap_or(0) as u16;
        let flags = d.int("fid_URB_TransferFlags").unwrap_or(0) as u32;
        let length = d.int("fid_URB_TransferBufferLength").unwrap_or(0) as u32;
        if tail == Tail::Start {
            // The URB goes out again: its last completion can't get a second
            // event any more.
            self.settle_urb(device, urb);
            if let (Mode::Capture, Some(target)) = (self.mode, target) {
                self.remember(
                    urb,
                    Start {
                        ts_us: ev.ts_us,
                        target,
                        function,
                        flags,
                        length,
                        setup: setup_fields(&d),
                    },
                );
            }
            return;
        }
        let data = d.bytes("fid_URB_TransferData").unwrap_or(&[]);
        if length > 0 {
            let c = self.stats.events.entry(key).or_default();
            if data.is_empty() {
                c.without_data += 1;
                // Not Windows leaving the data out, but a description that doesn't fit.
                if tail == Tail::StopWithData && d.int("fid_URB_TransferDataLength") != Some(0) {
                    c.data_unread += 1;
                }
            } else {
                c.with_data += 1;
            }
        }
        let status = status(
            d.int("fid_URB_Hdr_Status").unwrap_or(0) as u32,
            d.int("fid_IRP_NtStatus").unwrap_or(0) as u32,
        );
        let c = Completion {
            tag: Tag {
                event: ev.id,
                ts_us: ev.ts_us,
                device,
                urb,
                irp: d.int("fid_IRP_Ptr").unwrap_or(0),
                function,
                length,
                status,
                logged: data.len(),
            },
            target,
            flags,
            setup: setup_fields(&d),
            pipes: [
                d.int("fid_PipeHandle").unwrap_or(0),
                d.int("fid_URB_PipeHandle").unwrap_or(0),
            ],
            data: match self.mode {
                Mode::Capture => data.to_vec(),
                Mode::Count => Vec::new(),
            },
            mdl_only: d.int("fid_URB_TransferBuffer") == Some(0)
                && d.int("fid_URB_TransferBufferMDL").is_some_and(|m| m != 0),
            start: match self.mode {
                Mode::Capture => self.starts.remove(&urb),
                Mode::Count => None,
            },
        };
        self.complete(c);
    }

    /// A completion: merged with an earlier event of it, dropped when it is one
    /// whose completion was taken with as much data, taken now when it has all
    /// its data, else held for a second event that may have more.
    fn complete(&mut self, c: Completion) {
        let key = (c.tag.device, c.tag.urb);
        if let Some(i) = self
            .held
            .iter()
            .position(|h| (h.tag.device, h.tag.urb) == key)
        {
            let h = self.held.remove(i);
            if h.tag.twin(&c.tag) {
                self.stats.merged += 1;
                let (mut best, other) = if c.tag.logged > h.tag.logged {
                    (c, h)
                } else {
                    (h, c)
                };
                best.start = best.start.or(other.start);
                best.tag.ts_us = best.tag.ts_us.min(other.tag.ts_us);
                self.settle(best);
                return;
            }
            // An earlier completion of this URB: done.
            self.take(h);
        }
        if let Some(r) = self.recent.get(&key)
            && r.twin(&c.tag)
            && c.tag.logged <= r.logged
        {
            // The second event of a completion taken with at least as much data.
            self.stats.merged += 1;
            return;
        }
        // (A second event with more data than its twin already taken, which only
        // happens when events come out of order, is kept as a transfer of its own:
        // its data isn't lost.)
        self.settle(c);
    }

    fn settle(&mut self, c: Completion) {
        if c.whole() {
            self.take(c);
            return;
        }
        if self.held.len() >= MAX_HELD {
            let oldest = self.held.remove(0);
            self.take(oldest);
        }
        self.held.push(c);
    }

    /// Takes the held completions from before `before`, in the order they came.
    fn flush(&mut self, before: i64) {
        if !self.held.iter().any(|h| h.tag.ts_us < before) {
            return;
        }
        let (old, keep): (Vec<Completion>, Vec<Completion>) = std::mem::take(&mut self.held)
            .into_iter()
            .partition(|h| h.tag.ts_us < before);
        self.held = keep;
        for h in old {
            self.take(h);
        }
    }

    /// A URB that goes out again: its held completion is taken, and a completion
    /// of the new round isn't taken for a second event of the last.
    fn settle_urb(&mut self, device: u64, urb: u64) {
        if let Some(i) = self
            .held
            .iter()
            .position(|h| (h.tag.device, h.tag.urb) == (device, urb))
        {
            let h = self.held.remove(i);
            self.take(h);
        }
        self.recent.remove(&(device, urb));
    }

    /// Takes a completion: a transfer of the capture, or counted.
    fn take(&mut self, c: Completion) {
        if self.recent.len() >= MAX_RECENT {
            let newest = c.tag.ts_us;
            self.recent.retain(|_, t| newest - t.ts_us <= PAIR_US);
            if self.recent.len() >= MAX_RECENT {
                self.recent.clear();
            }
        }
        self.recent.insert((c.tag.device, c.tag.urb), c.tag);
        match (self.mode, c.target) {
            (Mode::Capture, Some(target)) => self.completed(c, target),
            (Mode::Count, _) => self.counted(c),
            (Mode::Capture, None) => {}
        }
    }

    /// Counts a completion's data.
    fn tally(&mut self, c: &Completion) {
        let t = &c.tag;
        let s = &mut self.stats;
        s.transfers += 1;
        if t.length == 0 {
            return;
        }
        if t.logged == 0 {
            s.without_data += 1;
            if c.mdl_only {
                s.mdl_only += 1;
            }
        } else {
            s.with_data += 1;
            s.data_bytes += t.logged as u64;
            if t.logged < t.length as usize {
                s.cut += 1;
            }
        }
    }

    /// Counts any device's completion (the probe).
    fn counted(&mut self, c: Completion) {
        let t = c.tag;
        let unnamed = t.function == urb_function::BULK_OR_INTERRUPT
            && self.endpoint(c.pipes, None, c.flags).is_none();
        self.tally(&c);
        let d = self.stats.devices.entry(t.device).or_default();
        d.transfers += 1;
        if t.logged > 0 {
            d.with_data += 1;
            d.data_bytes += t.logged as u64;
            if t.logged < t.length as usize {
                d.cut += 1;
            }
        } else if t.length > 0 {
            d.without_data += 1;
        }
        if unnamed {
            d.unnamed_endpoint += 1;
        }
    }

    fn remember(&mut self, urb: u64, s: Start) {
        if self.starts.len() >= MAX_STARTS {
            while let Some(old) = self.order.pop_front() {
                if self.starts.remove(&old).is_some() {
                    break;
                }
            }
        }
        if self.order.len() > MAX_STARTS * 2 {
            let starts = &self.starts;
            self.order.retain(|k| starts.contains_key(k));
        }
        self.order.push_back(urb);
        self.starts.insert(urb, s);
    }

    /// A selected device's transfer completed: its request and completion.
    fn completed(&mut self, c: Completion, target: usize) {
        let t = c.tag;
        let (bus, address) = (self.wants[target].bus, self.wants[target].address);
        let submitted = c.start.map_or(t.ts_us, |s| s.ts_us);
        let (endpoint, transfer, setup) = if t.function == urb_function::BULK_OR_INTERRUPT {
            let Some((endpoint, transfer)) = self.endpoint(c.pipes, Some(target), c.flags) else {
                self.stats.unnamed_endpoint += 1;
                return;
            };
            (endpoint, transfer, None)
        } else {
            // The older requests' wLength is the length asked for, which the
            // completion has replaced by the length transferred.
            let asked = c.start.map_or(t.length, |s| s.length);
            let Some(setup) = setup_packet(t.function, c.flags, c.setup, asked) else {
                return;
            };
            let endpoint = if setup[0] & 0x80 != 0 { 0x80 } else { 0 };
            (endpoint, Transfer::Control, Some(setup))
        };
        if transfer == Transfer::Isochronous {
            return;
        }
        self.tally(&c);
        let is_in = endpoint & 0x80 != 0;
        let id = self.id();
        let data = c.data;
        if transfer == Transfer::Control || !is_in {
            self.events.push(UsbEvent {
                ts_us: submitted,
                bus,
                address,
                endpoint,
                transfer,
                phase: Phase::Submit,
                id,
                status: Status::Ok,
                setup,
                data: if is_in { Vec::new() } else { data.clone() },
            });
        }
        self.events.push(UsbEvent {
            ts_us: t.ts_us,
            bus,
            address,
            endpoint,
            transfer,
            phase: Phase::Complete,
            id,
            status: t.status,
            setup: None,
            data: if is_in { data } else { Vec::new() },
        });
    }

    /// A bulk or interrupt transfer's endpoint: by the pipe UCX named, else the
    /// selected device's only endpoint of that direction.
    fn endpoint(&self, pipes: [u64; 2], target: Option<usize>, flags: u32) -> Option<(u8, Transfer)> {
        for key in pipes.into_iter().filter(|&k| k != 0) {
            if let Some(e) = self.endpoints.get(&key) {
                return Some((e.address, transfer_type(e.attributes)));
            }
        }
        let place = self.places.get(target?)?.as_ref()?;
        let is_in = flags & TRANSFER_DIRECTION_IN != 0;
        let mut it = place
            .endpoints
            .iter()
            .filter(|(a, attr)| (a & 0x80 != 0) == is_in && matches!(attr & 3, 2 | 3));
        let (address, attributes) = *it.next()?;
        it.next().is_none().then(|| (address, transfer_type(attributes)))
    }
}

/// Whose transfer an event is: its device handle, reading nothing past it (with
/// Windows' layout, else the built-in one).
fn device_of(ev: &Raw, layouts: Layouts) -> Option<u64> {
    [layouts.first(), layouts.fallback()]
        .into_iter()
        .flatten()
        .find_map(|s| {
            s.decode_until(ev.payload, ev.pointer, "fid_UsbDevice")
                .ok()
                .flatten()?
                .int("fid_UsbDevice")
        })
}

/// Whether a completion's data was read.
fn has_data(d: &Decoded) -> bool {
    d.bytes("fid_URB_TransferData").is_some_and(|b| !b.is_empty())
}

/// Reads a transfer event with Windows' layout, or with the built-in one where
/// Windows' fails, or reads no data of a completion with data although Windows
/// says it logged some (or names no length: a field under another name, or of a
/// type this reader takes for something else). The built-in layout then has to
/// read the data and the whole event. True when it was used.
fn read_transfer<'s, 'a>(
    ev: &Raw<'a>,
    layouts: Layouts<'s>,
    tail: Tail,
) -> Option<(Decoded<'s, 'a>, bool)> {
    let read = layouts.first()?.decode(ev.payload, ev.pointer);
    let Some(builtin) = layouts.fallback() else {
        return read.ok().map(|d| (d, false));
    };
    match read {
        Err(_) => builtin.decode(ev.payload, ev.pointer).ok().map(|d| (d, true)),
        Ok(d) if tail == Tail::StopWithData
            && !has_data(&d)
            && d.int("fid_URB_TransferDataLength") != Some(0) =>
        {
            match builtin.decode(ev.payload, ev.pointer) {
                Ok(b) if has_data(&b) && b.consumed() == ev.payload.len() => Some((b, true)),
                _ => Some((d, false)),
            }
        }
        Ok(d) => Some((d, false)),
    }
}

/// `USBD_TRANSFER_DIRECTION_IN` in a URB's `TransferFlags`.
const TRANSFER_DIRECTION_IN: u32 = 0x1;

/// URB function codes (usb.h).
pub mod urb_function {
    pub const CONTROL_TRANSFER: u16 = 0x08;
    pub const BULK_OR_INTERRUPT: u16 = 0x09;
    pub const GET_DESCRIPTOR_FROM_DEVICE: u16 = 0x0B;
    pub const CLASS_INTERFACE: u16 = 0x1B;
    pub const VENDOR_DEVICE: u16 = 0x17;
    pub const CONTROL_TRANSFER_EX: u16 = 0x32;
}

fn transfer_type(attributes: u8) -> Transfer {
    match attributes & 3 {
        0 => Transfer::Control,
        1 => Transfer::Isochronous,
        2 => Transfer::Bulk,
        _ => Transfer::Interrupt,
    }
}

/// How a transfer ended, from its URB's `USBD_STATUS` and its IRP's `NTSTATUS`.
pub fn status(usbd: u32, nt: u32) -> Status {
    /// `STATUS_CANCELLED`.
    const CANCELLED: u32 = 0xC000_0120;
    if usbd != 0 {
        return Status::from_usbd(usbd);
    }
    match nt {
        CANCELLED => Status::Cancelled,
        n if n >= 0xC000_0000 => Status::Error(i64::from(n)),
        _ => Status::Ok,
    }
}

/// The eight setup bytes as the URB's fields hold them.
fn setup_fields(d: &Decoded) -> [u8; 8] {
    let b = |n: &str| d.int(n).unwrap_or(0);
    let value = b("fid_URB_Setup_wValue") as u16;
    let index = b("fid_URB_Setup_wIndex") as u16;
    let length = b("fid_URB_Setup_wLength") as u16;
    let [v0, v1] = value.to_le_bytes();
    let [i0, i1] = index.to_le_bytes();
    let [l0, l1] = length.to_le_bytes();
    [
        b("fid_URB_Setup_bmRequestType") as u8,
        b("fid_URB_Setup_bRequest") as u8,
        v0,
        v1,
        i0,
        i1,
        l0,
        l1,
    ]
}

/// What an older control request stands for: request type (standard, class,
/// vendor), recipient, the request where the function implies it, and whether
/// data comes in.
fn older_request(function: u16, flags: u32) -> Option<(u8, u8, Option<u8>, bool)> {
    let data_in = flags & TRANSFER_DIRECTION_IN != 0;
    Some(match function {
        0x0B => (0, 0, Some(usb::GET_DESCRIPTOR), true),
        0x28 => (0, 1, Some(usb::GET_DESCRIPTOR), true),
        0x24 => (0, 2, Some(usb::GET_DESCRIPTOR), true),
        0x0C => (0, 0, Some(7), false),
        0x29 => (0, 1, Some(7), false),
        0x25 => (0, 2, Some(7), false),
        0x0D => (0, 0, Some(3), false),
        0x0E => (0, 1, Some(3), false),
        0x0F => (0, 2, Some(3), false),
        0x23 => (0, 3, Some(3), false),
        0x10 => (0, 0, Some(1), false),
        0x11 => (0, 1, Some(1), false),
        0x12 => (0, 2, Some(1), false),
        0x22 => (0, 3, Some(1), false),
        0x13 => (0, 0, Some(0), true),
        0x14 => (0, 1, Some(0), true),
        0x15 => (0, 2, Some(0), true),
        0x21 => (0, 3, Some(0), true),
        0x26 => (0, 0, Some(8), true),
        0x27 => (0, 1, Some(10), true),
        0x17 => (2, 0, None, data_in),
        0x18 => (2, 1, None, data_in),
        0x19 => (2, 2, None, data_in),
        0x20 => (2, 3, None, data_in),
        0x2A => (2, 0, None, true),
        0x1A => (1, 0, None, data_in),
        0x1B => (1, 1, None, data_in),
        0x1C => (1, 2, None, data_in),
        0x1F => (1, 3, None, data_in),
        _ => return None,
    })
}

/// A control transfer's setup packet: as the URB holds it for
/// `URB_FUNCTION_CONTROL_TRANSFER(_EX)`; for the older requests, whose URBs keep
/// the request, value and index in the same places but not the request type or
/// length, rebuilt from the function, the direction flag and `length` (the
/// buffer's length). `None` for functions that aren't control transfers.
pub fn setup_packet(function: u16, flags: u32, fields: [u8; 8], length: u32) -> Option<[u8; 8]> {
    if matches!(
        function,
        urb_function::CONTROL_TRANSFER | urb_function::CONTROL_TRANSFER_EX
    ) {
        return Some(fields);
    }
    let (kind, recipient, request, data_in) = older_request(function, flags)?;
    let mut s = fields;
    s[0] = if data_in { 0x80 } else { 0 } | (kind << 5) | recipient;
    if let Some(r) = request {
        s[1] = r;
    }
    let [l0, l1] = (length.min(0xFFFF) as u16).to_le_bytes();
    s[6] = l0;
    s[7] = l1;
    Some(s)
}

/// The endpoints (address, attributes) in a configuration descriptor.
pub fn endpoints_of(config: &[u8]) -> Vec<(u8, u8)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 2 <= config.len() {
        let len = usize::from(config[at]);
        if len < 2 {
            break;
        }
        if config[at + 1] == usb::DT_ENDPOINT && len >= 4 && at + 4 <= config.len() {
            out.push((config[at + 2], config[at + 3]));
        }
        at += len;
    }
    out
}

fn same_ports(path: &[u32], ports: &[u8]) -> bool {
    path.len() == ports.len() && path.iter().zip(ports).all(|(a, b)| *a == u32::from(*b))
}

fn port_path(d: &Decoded, depth: &str, path: &str) -> Vec<u32> {
    let depth = d.int(depth).unwrap_or(0) as usize;
    d.ints(path)
        .map(|p| p[..depth.min(p.len())].iter().map(|&n| n as u32).collect())
        .unwrap_or_default()
}

fn pci_of(d: &Decoded) -> Pci {
    Pci {
        bus: d.int("fid_PciBus").unwrap_or(0) as u32,
        device: d.int("fid_PciDevice").unwrap_or(0) as u32,
        function: d.int("fid_PciFunction").unwrap_or(0) as u32,
    }
}

/// The hub driver's description of a device.
fn hub_device(d: &Decoded) -> Option<HubDevice> {
    let handle = d.int("fid_UsbDevice")?;
    let vid = d.int("fid_idVendor")? as u16;
    let pid = d.int("fid_idProduct")? as u16;
    let pci = d.get("fid_PciDevice").map(|_| pci_of(d));
    let mut desc = Vec::with_capacity(18);
    for (name, size) in [
        ("fid_bLength", 1),
        ("fid_bDescriptorType", 1),
        ("fid_bcdUSB", 2),
        ("fid_bDeviceClass", 1),
        ("fid_bDeviceSubClass", 1),
        ("fid_bDeviceProtocol", 1),
        ("fid_bMaxPacketSize0", 1),
        ("fid_idVendor", 2),
        ("fid_idProduct", 2),
        ("fid_bcdDevice", 2),
        ("fid_iManufacturer", 1),
        ("fid_iProduct", 1),
        ("fid_iSerialNumber", 1),
        ("fid_bNumConfigurations", 1),
    ] {
        let v = d.int(name).unwrap_or(0);
        desc.extend_from_slice(&v.to_le_bytes()[..size]);
    }
    let configuration = d
        .bytes("fid_ConfigurationDescriptor")
        .filter(|c| usb::config_total_length(c).is_some_and(|n| n <= c.len()))
        .map(<[u8]>::to_vec)
        .unwrap_or_default();
    Some(HubDevice {
        handle,
        vid,
        pid,
        description: d.text("fid_DeviceDescription").unwrap_or_default().to_string(),
        port_path: port_path(d, "fid_PortPathDepth", "fid_PortPath"),
        pci,
        device_descriptor: desc,
        configuration,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::etw::schema::tests::Payload;
    use crate::etw::schema::builtin;

    pub const XHCI: Pci = Pci {
        bus: 0,
        device: 0x14,
        function: 0,
    };
    pub const ASMEDIA: Pci = Pci {
        bus: 5,
        device: 0,
        function: 0,
    };
    pub const CONTROLLER: u64 = 0xFFFF_A000_0000_1000;
    pub const CONTROLLER2: u64 = 0xFFFF_A000_0000_2000;

    /// Feeds an event with its built-in layout.
    pub fn feed(t: &mut Tracker, provider: u128, id: u16, ts_us: i64, p: Payload) {
        let schema = builtin(provider, id);
        feed_with(t, provider, id, ts_us, p, Layouts::builtin(schema.as_ref()));
    }

    /// Feeds an event with the layouts given.
    pub fn feed_with(t: &mut Tracker, provider: u128, id: u16, ts_us: i64, p: Payload, layouts: Layouts) {
        t.push(
            &Raw {
                provider,
                id,
                version: 0,
                ts_us,
                pointer: p.pointer,
                payload: &p.bytes,
            },
            layouts,
        );
    }

    fn path6(path: &[u32]) -> Payload {
        let mut p = Payload::new(8).u32(path.len() as u32);
        for i in 0..6 {
            p = p.u32(path.get(i).copied().unwrap_or(0));
        }
        p
    }

    pub fn controller(t: &mut Tracker, handle: u64, pci: Pci) {
        let p = Payload::new(8)
            .ptr(handle)
            .u32(5)
            .u32(pci.bus)
            .u32(pci.device)
            .u32(pci.function)
            .u32(0x8086)
            .u32(0x7AE0)
            .u32(0x11)
            .ansi("")
            .ansi("")
            .ansi("")
            .wide(r"\??\PCI#VEN_8086");
        feed(t, UCX, ucx::CONTROLLER_RUNDOWN, 0, p);
    }

    pub fn ucx_device(t: &mut Tracker, id: u16, controller: u64, handle: u64, path: &[u32]) {
        let p = Payload::new(8)
            .ptr(controller)
            .ptr(0xFFFF_B000_0000_0001)
            .ptr(handle)
            .u32(2)
            .raw(&path6(path).bytes);
        feed(t, UCX, id, 0, p);
    }

    pub fn endpoint(t: &mut Tracker, id: u16, device: u64, pipe: u64, address: u8, attributes: u8) {
        let p = Payload::new(8)
            .ptr(device)
            .ptr(pipe + 1)
            .ptr(pipe)
            .raw(&[7, 5, address, attributes, 64, 0, 1]);
        feed(t, UCX, id, 0, p);
    }

    /// A HID device with one interrupt IN and one interrupt OUT endpoint.
    pub fn config() -> Vec<u8> {
        usb::make_configuration(&[(0, usb::CLASS_HID, 0, &[0x81, 0x02], 64)])
    }

    #[allow(clippy::too_many_arguments)]
    pub fn hub(
        t: &mut Tracker,
        id: u16,
        handle: u64,
        vid: u16,
        pid: u16,
        path: &[u32],
        pci: Pci,
        configuration: &[u8],
    ) {
        let [v0, v1] = vid.to_le_bytes();
        let [p0, p1] = pid.to_le_bytes();
        let p = Payload::new(8)
            .ptr(0xFFFF_B000_0000_0001)
            .ptr(handle)
            .u32(path.last().copied().unwrap_or(0))
            .wide("USB Input Device")
            .wide(r"\??\USB#VID&PID#SERIAL123#{guid}")
            .raw(&[18, 1, 0x00, 0x02, 0, 0, 0, 64, v0, v1, p0, p1, 0x00, 0x01, 1, 2, 3, 1])
            .u16(configuration.len() as u16)
            .raw(configuration)
            .wide(r"\Device\USBPDO-9")
            .u8(0)
            .raw(&path6(path).bytes)
            .u32(pci.bus)
            .u32(pci.device)
            .u32(pci.function)
            .u32(0x8086)
            .u32(0x7AE0)
            .u32(0x11)
            .u32(1)
            .u32(0);
        feed(t, HUB3, id, 0, p);
    }

    fn rundowns_end(t: &mut Tracker) {
        feed(t, UCX, ucx::RUNDOWN_STOP, 5, Payload::new(8));
        feed(t, HUB3, hub3::RUNDOWN_STOP, 6, Payload::new(8));
    }

    /// The URB of a control transfer or an older control request.
    fn urb(function: u16, flags: u32, length: u32, setup: [u8; 8], pipe: u64) -> Payload {
        Payload::new(8)
            .u16(136)
            .u16(function)
            .u32(0)
            .ptr(0xD1)
            .ptr(0)
            .ptr(pipe)
            .u32(flags)
            .u32(length)
            .ptr(0xAAAA)
            .ptr(0)
            .ptr(0)
            .raw(&[0; 64])
            .raw(&setup)
    }

    pub fn bulk_urb(flags: u32, length: u32, pipe: u64, usbd: u32) -> Payload {
        Payload::new(8)
            .u16(72)
            .u16(urb_function::BULK_OR_INTERRUPT)
            .u32(usbd)
            .ptr(0xD1)
            .ptr(0)
            .ptr(pipe)
            .u32(flags)
            .u32(length)
            .ptr(0xAAAA)
            .ptr(0)
            .ptr(0)
            .raw(&[0; 64])
    }

    fn head(device: u64, pipe: u64, urb_ptr: u64) -> Payload {
        Payload::new(8)
            .ptr(CONTROLLER)
            .ptr(device)
            .ptr(pipe)
            .ptr(0xFFFF_C000_0000_0000 | urb_ptr)
            .ptr(urb_ptr)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn control(
        t: &mut Tracker,
        ts_us: i64,
        device: u64,
        urb_ptr: u64,
        start_function: Option<u16>,
        stop_function: u16,
        flags: u32,
        setup: [u8; 8],
        data: &[u8],
    ) {
        let length = data.len() as u32;
        if let Some(f) = start_function {
            let id = if f == urb_function::CONTROL_TRANSFER {
                ucx::CONTROL_START
            } else {
                ucx::LEGACY_FIRST + 19 // URB_FUNCTION_CLASS_INTERFACE: 53
            };
            let p = head(device, 0, urb_ptr).raw(&urb(f, flags, length, setup, 0).bytes);
            feed(t, UCX, id, ts_us - 100, p);
        }
        let p = head(device, 0, urb_ptr)
            .raw(&urb(stop_function, flags, length, setup, 0).bytes)
            .u32(0)
            .u16(data.len() as u16)
            .raw(data);
        feed(t, UCX, ucx::CONTROL_STOP_DATA, ts_us, p);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn bulk(
        t: &mut Tracker,
        ts_us: i64,
        device: u64,
        pipe: u64,
        urb_ptr: u64,
        flags: u32,
        length: u32,
        data: &[u8],
    ) {
        let p = head(device, pipe, urb_ptr)
            .raw(&bulk_urb(flags, length, pipe, 0).bytes)
            .u32(0)
            .u16(data.len() as u16)
            .raw(data);
        feed(t, UCX, ucx::BULK_STOP_DATA, ts_us, p);
    }

    /// A bulk or interrupt transfer's completion without its data (event 27).
    pub fn bulk_done(
        t: &mut Tracker,
        ts_us: i64,
        device: u64,
        pipe: u64,
        urb_ptr: u64,
        flags: u32,
        length: u32,
    ) {
        let p = head(device, pipe, urb_ptr)
            .raw(&bulk_urb(flags, length, pipe, 0).bytes)
            .u32(0);
        feed(t, UCX, ucx::BULK_STOP, ts_us, p);
    }

    pub const LIGHTS: u64 = 0xFFFF_D000_0000_0100;
    pub const KEYBOARD: u64 = 0xFFFF_D000_0000_0200;
    pub const LIGHTS_IN: u64 = 0xFFFF_E000_0000_0081;
    pub const LIGHTS_OUT: u64 = 0xFFFF_E000_0000_0002;
    pub const KEYBOARD_IN: u64 = 0xFFFF_E000_0000_1081;

    /// Two controllers; a lighting controller at port path 3.2 of the first, a
    /// keyboard at port 1 of the second; their endpoints.
    pub fn connected(mode: Mode) -> (Tracker, Arc<AtomicU64>) {
        let others = Arc::new(AtomicU64::new(0));
        let mut t = Tracker::new(mode, Arc::clone(&others));
        controller(&mut t, CONTROLLER, XHCI);
        controller(&mut t, CONTROLLER2, ASMEDIA);
        ucx_device(&mut t, ucx::DEVICE_RUNDOWN, CONTROLLER, LIGHTS, &[3, 2]);
        ucx_device(&mut t, ucx::DEVICE_RUNDOWN, CONTROLLER2, KEYBOARD, &[1]);
        endpoint(&mut t, ucx::ENDPOINT_RUNDOWN, LIGHTS, LIGHTS_IN, 0x81, 3);
        endpoint(&mut t, ucx::ENDPOINT_RUNDOWN, LIGHTS, LIGHTS_OUT, 0x02, 3);
        endpoint(&mut t, ucx::ENDPOINT_RUNDOWN, KEYBOARD, KEYBOARD_IN, 0x81, 3);
        // The hub driver's handles are its own: the join goes by port path.
        hub(&mut t, hub3::DEVICE_RUNDOWN, 0x77, 0x0CF2, 0xA102, &[3, 2], XHCI, &config());
        hub(&mut t, hub3::DEVICE_RUNDOWN, 0x78, 0x046D, 0xC31C, &[1], ASMEDIA, &[]);
        assert!(!t.rundown_done());
        rundowns_end(&mut t);
        assert!(t.rundown_done());
        (t, others)
    }

    pub fn lights() -> Want {
        Want {
            vid: 0x0CF2,
            pid: 0xA102,
            ports: vec![3, 2],
            pci: Some((0x14, 0)),
            bus: 1,
            address: 7,
            name: "UNI HUB".into(),
        }
    }

    #[test]
    fn location_paths_give_the_controller() {
        assert_eq!(location_pci("PCIROOT(0)#PCI(1400)#USBROOT(0)"), Some((0x14, 0)));
        assert_eq!(
            location_pci("PCIROOT(0)#PCI(0801)#PCI(0003)#USBROOT(0)"),
            Some((0, 3))
        );
        assert_eq!(location_pci("001"), None);
        assert_eq!(location_pci("PCI(12)"), None);
        assert_eq!(XHCI.text(), "00:14.0");
    }

    #[test]
    fn a_device_described_again_replaces_itself_only() {
        let mut t = Tracker::new(Mode::Count, Arc::default());
        let rundown = hub3::DEVICE_RUNDOWN;
        hub(&mut t, rundown, 0x10, 0x1234, 1, &[], XHCI, &config());
        hub(&mut t, rundown, 0x11, 0x1234, 2, &[], XHCI, &config());
        hub(&mut t, rundown, 0x11, 0x1234, 2, &[], XHCI, &config());
        hub(&mut t, rundown, 0x20, 0x1234, 3, &[4], XHCI, &config());
        // Another device now at the same place.
        hub(&mut t, rundown, 0x21, 0x1234, 4, &[4], XHCI, &config());
        let pids: Vec<u16> = t.hubs().iter().map(|h| h.pid).collect();
        assert_eq!(pids, [1, 2, 4]);
    }

    #[test]
    fn selected_devices_get_a_bus_per_controller_and_their_address() {
        use crate::devices::UsbDevice;
        let dev = |bus: &str, address: u8, ports: Vec<u8>, product: Option<&str>| UsbDevice {
            vid: 0x0CF2,
            pid: 0xA102,
            bus: bus.into(),
            address,
            ports,
            product: product.map(str::to_string),
            ..Default::default()
        };
        let w = wants(&[
            dev("PCIROOT(0)#PCI(1400)#USBROOT(0)", 7, vec![3, 2], Some("UNI HUB")),
            dev("PCIROOT(0)#PCI(0201)#USBROOT(0)", 3, vec![1], None),
            dev("PCIROOT(0)#PCI(1400)#USBROOT(0)", 0, vec![4], Some("")),
        ]);
        assert_eq!(
            w.iter().map(|w| (w.bus, w.address)).collect::<Vec<_>>(),
            [(1, 7), (2, 3), (1, 202)]
        );
        assert_eq!(w[0], lights());
        assert_eq!(w[1].pci, Some((2, 1)));
        assert_eq!((w[1].name.as_str(), w[2].name.as_str()), ("0cf2:a102", "0cf2:a102"));
    }

    #[test]
    fn the_selected_device_is_found_by_ids_ports_and_controller() {
        let (t, _) = connected(Mode::Capture);
        let f = t.find(&lights()).unwrap();
        assert_eq!(f.handles, [LIGHTS]);
        assert_eq!((f.hub.vid, f.hub.port_path.as_slice()), (0x0CF2, &[3u32, 2][..]));
        assert_eq!(f.hub.device_descriptor.len(), 18);
        assert_eq!(usb::device_descriptor(&f.hub.device_descriptor).unwrap().pid, 0xA102);
        assert_eq!(endpoints_of(&f.hub.configuration), [(0x81, 3), (0x02, 3)]);
        // Unknown ids: the device is on a controller the trace doesn't cover.
        let other = Want {
            vid: 0x1234,
            ..lights()
        };
        assert!(t.find(&other).unwrap_err().contains("USB 2"));
        // Without ports or a controller, unique ids are enough.
        let loose = Want {
            ports: vec![],
            pci: None,
            ..lights()
        };
        assert_eq!(t.find(&loose).unwrap().handles, [LIGHTS]);
        assert!(Tracker::new(Mode::Capture, Arc::default()).find(&lights()).is_err());
    }

    #[test]
    fn identical_devices_are_told_apart_by_port_or_refused() {
        let (mut t, _) = connected(Mode::Capture);
        let twin = 0xFFFF_D000_0000_0300;
        ucx_device(&mut t, ucx::DEVICE_CREATE, CONTROLLER, twin, &[4]);
        hub(&mut t, hub3::DEVICE_READY, 0x79, 0x0CF2, 0xA102, &[4], XHCI, &config());
        assert_eq!(t.find(&lights()).unwrap().handles, [LIGHTS]);
        let at_4 = Want {
            ports: vec![4],
            ..lights()
        };
        assert_eq!(t.find(&at_4).unwrap().handles, [twin]);
        let nowhere = Want {
            ports: vec![],
            pci: None,
            ..lights()
        };
        assert!(t.find(&nowhere).unwrap_err().contains("more than one"));
    }

    #[test]
    fn other_devices_are_dropped_before_their_data_is_read() {
        let (mut t, others) = connected(Mode::Capture);
        t.select(vec![lights()]).unwrap();
        // A key press: only counted. The event is cut after the device handle,
        // so reading any further would have failed.
        let p = head(KEYBOARD, KEYBOARD_IN, 0x500);
        feed(&mut t, UCX, ucx::BULK_STOP_DATA, 10, Payload::new(8).raw(&p.bytes[..16]));
        bulk(&mut t, 11, KEYBOARD, KEYBOARD_IN, 0x500, 1, 8, &[0, 0, 4, 0, 0, 0, 0, 0]);
        assert_eq!(others.load(Ordering::Relaxed), 2);
        assert!(t.take_events().is_empty());
        assert_eq!(t.stats.unreadable, 0);
        // Requests on their way count once, at their completion.
        let start = head(KEYBOARD, KEYBOARD_IN, 0x501).raw(&bulk_urb(1, 8, KEYBOARD_IN, 0).bytes);
        feed(&mut t, UCX, ucx::BULK_START, 12, start);
        assert_eq!(others.load(Ordering::Relaxed), 2);
        // Counted per kind of event, but not even their size is taken.
        let c = t.stats.events[&(UCX, ucx::BULK_STOP_DATA, 0)];
        assert_eq!((c.count, c.others, c.sized(), c.bytes, c.max), (2, 2, 0, 0, 0));
        assert_eq!((c.with_data, c.without_data), (0, 0));
        assert_eq!(t.stats.events[&(UCX, ucx::BULK_START, 0)].others, 1);
        let _ = t.finish();
        assert_eq!((t.stats.transfers, t.stats.without_data), (0, 0));
        assert!(t.completions_text().is_empty() && t.notes().is_empty() && t.data_notes().is_empty());
    }

    #[test]
    fn a_feature_report_becomes_a_request_and_its_completion() {
        let (mut t, _) = connected(Mode::Capture);
        t.select(vec![lights()]).unwrap();
        // HidD_SetFeature: URB_FUNCTION_CLASS_INTERFACE, completed as a control
        // transfer with its setup packet filled in.
        let setup = [0x21, 0x09, 0x05, 0x03, 0x00, 0x00, 0x04, 0x00];
        control(
            &mut t,
            1_000,
            LIGHTS,
            0x9000,
            Some(urb_function::CLASS_INTERFACE),
            urb_function::CONTROL_TRANSFER,
            0,
            setup,
            &[5, 0xFF, 0, 0],
        );
        let ev = t.take_events();
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].phase, Phase::Submit);
        assert_eq!(ev[0].ts_us, 900, "sent when it was dispatched");
        assert_eq!((ev[0].bus, ev[0].address, ev[0].endpoint), (1, 7, 0));
        assert_eq!(ev[0].setup, Some(setup));
        assert_eq!(ev[0].data, [5, 0xFF, 0, 0]);
        assert_eq!(ev[1].phase, Phase::Complete);
        assert_eq!((ev[1].ts_us, ev[1].id), (1_000, ev[0].id));
        assert!(ev[1].data.is_empty() && ev[1].status.is_ok());
        assert_eq!(t.stats.transfers, 1);
    }

    #[test]
    fn older_requests_completed_under_their_own_function_get_their_setup_rebuilt() {
        let (mut t, _) = connected(Mode::Capture);
        t.select(vec![lights()]).unwrap();
        // GET_REPORT (feature 5) as URB_FUNCTION_CLASS_INTERFACE with the IN flag:
        // the URB holds the request, value and index, not the type or length.
        let fields = [0, 0x01, 0x05, 0x03, 0x00, 0x00, 0, 0];
        control(
            &mut t,
            2_000,
            LIGHTS,
            0x9100,
            Some(urb_function::CLASS_INTERFACE),
            urb_function::CLASS_INTERFACE,
            1,
            fields,
            &[5, 1, 2, 3],
        );
        let ev = t.take_events();
        assert_eq!(ev[0].setup, Some([0xA1, 0x01, 0x05, 0x03, 0, 0, 4, 0]));
        assert!(ev[0].data.is_empty());
        assert_eq!(ev[1].endpoint, 0x80);
        assert_eq!(ev[1].data, [5, 1, 2, 3]);
        // A device descriptor request: the request is implied by the function.
        assert_eq!(
            setup_packet(urb_function::GET_DESCRIPTOR_FROM_DEVICE, 1, [0, 0, 0, 1, 0, 0, 0, 0], 18),
            Some([0x80, 6, 0, 1, 0, 0, 18, 0])
        );
        assert_eq!(
            setup_packet(urb_function::VENDOR_DEVICE, 0, [0, 0xA5, 1, 0, 2, 0, 0, 0], 0),
            Some([0x40, 0xA5, 1, 0, 2, 0, 0, 0])
        );
        assert_eq!(setup_packet(0x00, 0, [0; 8], 0), None, "SELECT_CONFIGURATION");
    }

    #[test]
    fn interrupt_transfers_take_their_endpoint_from_the_pipe() {
        let (mut t, _) = connected(Mode::Capture);
        t.select(vec![lights()]).unwrap();
        bulk(&mut t, 3_000, LIGHTS, LIGHTS_OUT, 0x9200, 0, 3, &[1, 2, 3]);
        bulk(&mut t, 3_100, LIGHTS, LIGHTS_IN, 0x9201, 1, 2, &[9, 9]);
        let ev = t.take_events();
        assert_eq!(ev.len(), 3, "OUT: request and completion; IN: completion");
        assert_eq!((ev[0].endpoint, ev[0].transfer), (0x02, Transfer::Interrupt));
        assert_eq!(ev[0].data, [1, 2, 3]);
        assert_eq!((ev[2].endpoint, ev[2].phase), (0x81, Phase::Complete));
        assert_eq!(ev[2].data, [9, 9]);
        // An unknown pipe: the configuration's only IN endpoint.
        bulk(&mut t, 3_200, LIGHTS, 0x1234, 0x9202, 1, 1, &[7]);
        assert_eq!(t.take_events()[0].endpoint, 0x81);
        assert_eq!(t.stats.unnamed_endpoint, 0);
    }

    #[test]
    fn unnamed_endpoints_and_cut_transfers_are_noted() {
        let (mut t, _) = connected(Mode::Capture);
        let mut w = lights();
        w.ports = vec![3, 2];
        t.select(vec![w]).unwrap();
        // No such pipe, and the device has two OUT endpoints: left out.
        t.places[0].as_mut().unwrap().endpoints = vec![(0x01, 2), (0x02, 2)];
        bulk(&mut t, 4_000, LIGHTS, 0x4321, 0x9300, 0, 3, &[1, 2, 3]);
        assert!(t.take_events().is_empty());
        assert_eq!(t.stats.unnamed_endpoint, 1);
        // 5000 bytes sent, 4096 logged.
        bulk(&mut t, 4_100, LIGHTS, LIGHTS_OUT, 0x9301, 0, 5000, &[0; 4096]);
        assert_eq!(t.take_events()[0].data.len(), 4096);
        let notes = t.notes();
        assert!(notes.iter().any(|n| n.contains("first 4 KB")), "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("left out")), "{notes:?}");
    }

    #[test]
    fn statuses_come_from_the_urb_then_the_irp() {
        assert_eq!(status(0, 0), Status::Ok);
        assert_eq!(status(0xC000_0004, 0xC000_0001), Status::Stall);
        assert_eq!(status(0xC001_0000, 0), Status::Cancelled);
        assert_eq!(status(0, 0xC000_0120), Status::Cancelled);
        assert_eq!(status(0, 0xC000_000D), Status::Error(0xC000_000D));
        assert_eq!(status(0, 0x0000_0103), Status::Ok);
    }

    #[test]
    fn a_device_plugged_in_again_is_captured_again() {
        let (mut t, others) = connected(Mode::Capture);
        t.select(vec![lights()]).unwrap();
        ucx_device(&mut t, ucx::DEVICE_DELETE, CONTROLLER, LIGHTS, &[3, 2]);
        assert!(t.hubs().iter().all(|h| h.vid != 0x0CF2));
        let again = 0xFFFF_D000_0000_0400;
        ucx_device(&mut t, ucx::DEVICE_CREATE, CONTROLLER, again, &[3, 2]);
        // Enumeration traffic before the hub driver says what it is: not kept.
        bulk(&mut t, 5_000, again, 0, 0x9400, 1, 1, &[1]);
        assert_eq!(others.load(Ordering::Relaxed), 1);
        endpoint(&mut t, ucx::ENDPOINT_CREATE, again, 0xFFFF_E000_0000_0481, 0x81, 3);
        hub(&mut t, hub3::DEVICE_READY, 0x99, 0x0CF2, 0xA102, &[3, 2], XHCI, &config());
        bulk(&mut t, 5_100, again, 0xFFFF_E000_0000_0481, 0x9401, 1, 1, &[2]);
        let ev = t.take_events();
        assert_eq!((ev.len(), ev[0].bus, ev[0].address), (1, 1, 7));
        assert!(t.notes().iter().any(|n| n.contains("plugged in again")));
        // Another device in that port is not taken for it.
        let (mut t, _) = connected(Mode::Capture);
        t.select(vec![lights()]).unwrap();
        ucx_device(&mut t, ucx::DEVICE_DELETE, CONTROLLER, LIGHTS, &[3, 2]);
        ucx_device(&mut t, ucx::DEVICE_CREATE, CONTROLLER, again, &[3, 2]);
        hub(&mut t, hub3::DEVICE_READY, 0x99, 0x1B1C, 0x0C10, &[3, 2], XHCI, &[]);
        bulk(&mut t, 5_200, again, 0, 0x9402, 1, 1, &[2]);
        assert!(t.take_events().is_empty());
    }

    #[test]
    fn control_requests_without_a_completion_are_kept_as_requests() {
        let (mut t, _) = connected(Mode::Capture);
        t.select(vec![lights()]).unwrap();
        let setup = [0x21, 0x09, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00];
        let start = head(LIGHTS, 0, 0x9500).raw(&urb(urb_function::CLASS_INTERFACE, 0, 64, setup, 0).bytes);
        feed(&mut t, UCX, 53, 6_000, start);
        assert!(t.take_events().is_empty());
        let left = t.finish();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].phase, Phase::Submit);
        assert_eq!(left[0].setup, Some([0x21, 0x09, 0x00, 0x02, 0, 0, 64, 0]));
    }

    #[test]
    fn a_capture_made_from_the_trace_keeps_the_selected_devices_commands() {
        use crate::format::{CaptureDevice, Dir, Report};
        use crate::session::{Limits, Meta, Session, Target};
        let (mut t, others) = connected(Mode::Capture);
        let found = t.select(vec![lights()]).unwrap();
        let mut device = CaptureDevice {
            vid: 0x0CF2,
            pid: 0xA102,
            name: "UNI HUB".into(),
            ..Default::default()
        };
        crate::session::set_configuration(&mut device, &found[0].hub.configuration);
        let meta = Meta {
            id: "20261211-120000-0001".into(),
            source: crate::format::source::ETW.into(),
            tool: "Candela test".into(),
            note: String::new(),
            started_us: 0,
            align_clocks: false,
            limits: Limits::default(),
            keep_keyboard_answers: false,
        };
        let mut s = Session::new(
            meta,
            vec![Target {
                device,
                bus: 1,
                address: 7,
            }],
            &[],
        );
        control(
            &mut t,
            1_000,
            LIGHTS,
            0x9000,
            Some(urb_function::CLASS_INTERFACE),
            urb_function::CONTROL_TRANSFER,
            0,
            [0x21, 0x09, 0x05, 0x03, 0, 0, 4, 0],
            &[5, 0xFF, 0, 0],
        );
        bulk(&mut t, 1_100, KEYBOARD, KEYBOARD_IN, 0x500, 1, 8, &[0, 0, 4, 0, 0, 0, 0, 0]);
        bulk(&mut t, 1_200, LIGHTS, LIGHTS_OUT, 0x9001, 0, 2, &[0xA0, 0x01]);
        s.push(t.take_events());
        s.count_others(others.swap(0, Ordering::Relaxed));
        let c = s.finish(2_000);
        assert_eq!(c.packets.len(), 2, "{:?}", c.packets);
        let p = &c.packets[0];
        assert_eq!((p.report, p.report_id, p.dir), (Some(Report::Feature), Some(5), Dir::Out));
        assert_eq!(p.data, [5, 0xFF, 0, 0]);
        assert_eq!((c.packets[1].ep, c.packets[1].data.as_slice()), (Some(2), &[0xA0, 1][..]));
        assert_eq!(c.dropped.other_devices, 1, "the key press, only counted");
        assert_eq!(c.source, "etw");
    }

    #[test]
    fn counting_keeps_nothing_and_counts_every_device() {
        let (mut t, others) = connected(Mode::Count);
        bulk(&mut t, 10, KEYBOARD, KEYBOARD_IN, 0x500, 1, 8, &[0, 0, 4, 0, 0, 0, 0, 0]);
        bulk(&mut t, 11, LIGHTS, LIGHTS_OUT, 0x600, 0, 5000, &[0; 4096]);
        bulk(&mut t, 12, LIGHTS, 0x999, 0x601, 0, 1, &[1]);
        assert!(t.take_events().is_empty() && t.finish().is_empty());
        assert_eq!(others.load(Ordering::Relaxed), 0);
        let k = t.stats.devices[&KEYBOARD];
        assert_eq!((k.transfers, k.with_data, k.data_bytes), (1, 1, 8));
        let l = t.stats.devices[&LIGHTS];
        assert_eq!((l.transfers, l.cut, l.unnamed_endpoint), (2, 1, 1));
        let c = t.stats.events[&(UCX, ucx::BULK_STOP_DATA, 0)];
        assert_eq!(c.count, 3);
        assert!(c.min < c.max);
        assert_eq!(t.endpoint_count(LIGHTS), 2);
        assert_eq!(t.controllers(), [XHCI, ASMEDIA]);
        assert_eq!(t.ucx_devices().len(), 2);
    }

    /// A completion (21, 22, 27, 28 or 29) of the URB at `urb_ptr`: the head, the
    /// URB given, the status and, for the events that carry data, `data`.
    pub fn done_payload(id: u16, device: u64, pipe: u64, urb_ptr: u64, urb: &Payload, data: &[u8]) -> Payload {
        let p = head(device, pipe, urb_ptr).raw(&urb.bytes).u32(0);
        if ucx::WITH_DATA.contains(&id) {
            p.u16(data.len() as u16).raw(data)
        } else {
            p
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn done(
        t: &mut Tracker,
        id: u16,
        ts_us: i64,
        device: u64,
        pipe: u64,
        urb_ptr: u64,
        urb: &Payload,
        data: &[u8],
    ) {
        feed(t, UCX, id, ts_us, done_payload(id, device, pipe, urb_ptr, urb, data));
    }

    /// SET_REPORT (feature 5) with 4 bytes.
    const SET_FEATURE: [u8; 8] = [0x21, 0x09, 0x05, 0x03, 0x00, 0x00, 0x04, 0x00];

    fn control_urb(length: u32, setup: [u8; 8]) -> Payload {
        urb(urb_function::CONTROL_TRANSFER, 0, length, setup, 0)
    }

    /// Everything the tracker made, held completions included.
    fn all_events(t: &mut Tracker) -> Vec<UsbEvent> {
        let mut ev = t.take_events();
        ev.extend(t.finish());
        ev
    }

    #[test]
    fn a_completion_logged_with_and_without_its_data_is_one_transfer() {
        // Windows may log a control transfer as 21 and as 22, in either order.
        for (first, second) in [
            (ucx::CONTROL_STOP, ucx::CONTROL_STOP_DATA),
            (ucx::CONTROL_STOP_DATA, ucx::CONTROL_STOP),
        ] {
            let (mut t, _) = connected(Mode::Capture);
            t.select(vec![lights()]).unwrap();
            let u = control_urb(4, SET_FEATURE);
            done(&mut t, first, 1_000, LIGHTS, 0, 0x9000, &u, &[5, 0xFF, 0, 0]);
            done(&mut t, second, 1_002, LIGHTS, 0, 0x9000, &u, &[5, 0xFF, 0, 0]);
            let ev = all_events(&mut t);
            assert_eq!(ev.len(), 2, "a request and its completion: {ev:?}");
            assert_eq!((ev[0].setup, ev[0].data.as_slice()), (Some(SET_FEATURE), &[5, 0xFF, 0, 0][..]));
            assert_eq!((ev[1].phase, ev[1].ts_us), (Phase::Complete, 1_000));
            let s = &t.stats;
            assert_eq!((s.transfers, s.with_data, s.without_data, s.merged), (1, 1, 0, 1));
            // Each kind of event's own count says which one carried the data.
            assert_eq!(s.events[&(UCX, ucx::CONTROL_STOP, 0)].without_data, 1);
            assert_eq!(s.events[&(UCX, ucx::CONTROL_STOP_DATA, 0)].with_data, 1);
            assert!(t.notes().is_empty() && t.data_notes().is_empty(), "{:?}", t.data_notes());
        }
    }

    #[test]
    fn a_bulk_transfer_logged_three_times_is_one_transfer_with_all_its_data() {
        // PartialDataBusTrace and FullDataBusTrace both on: 27, 28 (part of the
        // data) and 29 for one completion, in any order.
        for order in [
            [ucx::BULK_STOP, ucx::BULK_STOP_PARTIAL, ucx::BULK_STOP_DATA],
            [ucx::BULK_STOP_DATA, ucx::BULK_STOP_PARTIAL, ucx::BULK_STOP],
            [ucx::BULK_STOP_PARTIAL, ucx::BULK_STOP, ucx::BULK_STOP_DATA],
        ] {
            for mode in [Mode::Capture, Mode::Count] {
                let (mut t, _) = connected(mode);
                t.select(vec![lights()]).unwrap();
                let u = bulk_urb(0, 3, LIGHTS_OUT, 0);
                for (i, id) in order.into_iter().enumerate() {
                    let data: &[u8] = if id == ucx::BULK_STOP_PARTIAL { &[1, 2] } else { &[1, 2, 3] };
                    done(&mut t, id, 3_000 + i as i64, LIGHTS, LIGHTS_OUT, 0x9200, &u, data);
                }
                let ev = all_events(&mut t);
                let s = &t.stats;
                assert_eq!((s.transfers, s.with_data, s.merged, s.cut), (1, 1, 2, 0), "{order:?}");
                if mode == Mode::Capture {
                    assert_eq!(ev.len(), 2, "{order:?}: {ev:?}");
                    assert_eq!((ev[0].endpoint, ev[0].data.as_slice()), (0x02, &[1, 2, 3][..]));
                } else {
                    assert!(ev.is_empty());
                    assert_eq!(s.data_bytes, 3, "the most data either had, once");
                    assert_eq!(s.devices[&LIGHTS].transfers, 1);
                }
            }
        }
    }

    #[test]
    fn transfers_that_came_without_their_data_are_kept_and_noted() {
        // Only the completions without data, as in a capture made with
        // FullDataBusTrace alone.
        let (mut t, _) = connected(Mode::Capture);
        t.select(vec![lights()]).unwrap();
        done(&mut t, ucx::CONTROL_STOP, 1_000, LIGHTS, 0, 0x9000, &control_urb(4, SET_FEATURE), &[]);
        assert!(t.take_events().is_empty(), "held for a second event with its data");
        let write = bulk_urb(0, 3, LIGHTS_OUT, 0);
        done(&mut t, ucx::BULK_STOP, 1_500, LIGHTS, LIGHTS_OUT, 0x9001, &write, &[]);
        assert!(t.take_events().is_empty());
        // A later event: the control transfer can't get its data any more.
        done(&mut t, ucx::BULK_STOP, 2_100, LIGHTS, LIGHTS_OUT, 0x9002, &write, &[]);
        let ev = t.take_events();
        assert_eq!(ev.len(), 2, "{ev:?}");
        assert_eq!((ev[0].setup, ev[0].data.len()), (Some(SET_FEATURE), 0));
        let ev = t.finish();
        assert_eq!(ev.len(), 4, "both writes, at the end: {ev:?}");
        assert!(ev.iter().all(|e| e.endpoint == 2 && e.data.is_empty()));
        let s = &t.stats;
        assert_eq!((s.transfers, s.with_data, s.without_data, s.merged), (3, 0, 3, 0));
        assert!(t.notes().is_empty(), "the capture's summary of the tracing says it");
        let notes = t.data_notes();
        assert!(
            notes.iter().any(|n| n.starts_with("none of the 3 transfers that moved data came with it")
                && n.ends_with("(events that came: 21 (control transfer done) ×1, 27 (bulk/interrupt transfer done) ×2)")),
            "{notes:?}"
        );
    }

    #[test]
    fn a_urb_sent_again_is_a_new_transfer_and_one_event_never_pairs_with_itself() {
        let (mut t, _) = connected(Mode::Count);
        let u = bulk_urb(1, 8, KEYBOARD_IN, 0);
        // Completed without its data, sent again, completed with data, all within
        // the pairing time: two transfers.
        done(&mut t, ucx::BULK_STOP, 100, KEYBOARD, KEYBOARD_IN, 0x500, &u, &[]);
        feed(&mut t, UCX, ucx::BULK_START, 300, head(KEYBOARD, KEYBOARD_IN, 0x500).raw(&u.bytes));
        done(&mut t, ucx::BULK_STOP_DATA, 500, KEYBOARD, KEYBOARD_IN, 0x500, &u, &[0; 8]);
        // A device polled faster than that, its requests not traced: the same
        // event twice is two transfers.
        done(&mut t, ucx::BULK_STOP_DATA, 700, KEYBOARD, KEYBOARD_IN, 0x500, &u, &[1; 8]);
        done(&mut t, ucx::BULK_STOP, 800, KEYBOARD, KEYBOARD_IN, 0x501, &u, &[]);
        done(&mut t, ucx::BULK_STOP, 900, KEYBOARD, KEYBOARD_IN, 0x501, &u, &[]);
        let _ = t.finish();
        let s = &t.stats;
        assert_eq!((s.transfers, s.with_data, s.without_data, s.merged), (5, 2, 3, 0));
        assert_eq!(s.devices[&KEYBOARD].transfers, 5);
        assert_eq!(s.devices[&KEYBOARD].without_data, 3);
        // A different outcome isn't the same completion either.
        let (mut t, _) = connected(Mode::Count);
        let mut failed = bulk_urb(1, 8, KEYBOARD_IN, 0);
        failed.bytes[4..8].copy_from_slice(&0xC000_0004_u32.to_le_bytes());
        done(&mut t, ucx::BULK_STOP, 100, KEYBOARD, KEYBOARD_IN, 0x500, &failed, &[]);
        done(&mut t, ucx::BULK_STOP_DATA, 150, KEYBOARD, KEYBOARD_IN, 0x500, &u, &[0; 8]);
        let _ = t.finish();
        assert_eq!((t.stats.transfers, t.stats.merged), (2, 0));
    }

    /// Event 22's built-in layout with the field `name` changed.
    fn changed(name: &str, change: impl FnOnce(&mut crate::etw::schema::Field)) -> crate::etw::schema::Schema {
        let mut s = builtin(UCX, ucx::CONTROL_STOP_DATA).unwrap();
        change(s.fields.iter_mut().find(|f| f.name == name).unwrap());
        s
    }

    #[test]
    fn data_windows_describes_otherwise_is_read_with_the_built_in_layout() {
        use crate::etw::schema::Count;
        let b = builtin(UCX, ucx::CONTROL_STOP_DATA).unwrap();
        let mut both_renamed = changed("fid_URB_TransferData", |f| f.name = "Data".into());
        both_renamed.fields[7].name = "DataLength".into();
        let variants = [
            ("the data under another name", changed("fid_URB_TransferData", |f| f.name = "TransferData".into())),
            ("the data and its length under other names", both_renamed),
            ("the data as one byte", changed("fid_URB_TransferData", |f| f.count = Count::One)),
            ("more data than the event has", changed("fid_URB_TransferData", |f| f.count = Count::Fixed(5000))),
        ];
        for (what, tdh) in &variants {
            let (mut t, _) = connected(Mode::Capture);
            t.select(vec![lights()]).unwrap();
            let p = done_payload(ucx::CONTROL_STOP_DATA, LIGHTS, 0, 0x9000, &control_urb(4, SET_FEATURE), &[5, 0xFF, 0, 0]);
            let layouts = Layouts { tdh: Some(tdh), builtin: Some(&b) };
            feed_with(&mut t, UCX, ucx::CONTROL_STOP_DATA, 1_000, p, layouts);
            let ev = all_events(&mut t);
            assert_eq!(ev.len(), 2, "{what}");
            assert_eq!(ev[0].data, [5, 0xFF, 0, 0], "{what}");
            let c = t.stats.events[&(UCX, ucx::CONTROL_STOP_DATA, 0)];
            assert_eq!((c.fallback, c.with_data, c.source), (1, 1, Source::Tdh), "{what}");
            assert_eq!((t.stats.fallback, t.stats.unreadable), (1, 0), "{what}");
        }
        // Not when Windows' layout reads the data, nor when Windows says it logged
        // none, nor when the built-in layout doesn't fit the event either (it would
        // take something else for the data).
        let (mut t, _) = connected(Mode::Capture);
        t.select(vec![lights()]).unwrap();
        let same = Layouts { tdh: Some(&b), builtin: Some(&b) };
        let renamed = Layouts { tdh: Some(&variants[0].1), builtin: Some(&b) };
        let u = control_urb(4, SET_FEATURE);
        let read = done_payload(ucx::CONTROL_STOP_DATA, LIGHTS, 0, 0x9000, &u, &[5, 0xFF, 0, 0]);
        feed_with(&mut t, UCX, ucx::CONTROL_STOP_DATA, 1_000, read, same);
        let none = done_payload(ucx::CONTROL_STOP_DATA, LIGHTS, 0, 0x9001, &u, &[]);
        feed_with(&mut t, UCX, ucx::CONTROL_STOP_DATA, 1_100, none, same);
        let longer = done_payload(ucx::CONTROL_STOP_DATA, LIGHTS, 0, 0x9002, &u, &[5, 0xFF, 0, 0]).u32(7);
        feed_with(&mut t, UCX, ucx::CONTROL_STOP_DATA, 1_200, longer, renamed);
        let ev = all_events(&mut t);
        assert_eq!(ev.len(), 6, "{ev:?}");
        let data: Vec<&[u8]> = ev.iter().filter(|e| e.phase == Phase::Submit).map(|e| e.data.as_slice()).collect();
        assert_eq!(data, [&[5, 0xFF, 0, 0][..], &[], &[]]);
        let s = &t.stats;
        assert_eq!((s.fallback, s.with_data, s.without_data), (0, 1, 2));
        // Windows logged none of the second's data, but the third's: that one is
        // Candela's to fix, and said so.
        assert_eq!((t.data_unread(), s.events[&(UCX, ucx::CONTROL_STOP_DATA, 0)].data_unread), (1, 1));
        let notes = t.data_notes();
        assert!(
            notes[0].starts_with("2 of the 3 transfers that moved data came without it: Windows' USB tracing sent data in 1 event that Candela couldn't read"),
            "{notes:?}"
        );
    }

    #[test]
    fn events_windows_can_t_describe_are_read_with_the_built_in_layout_or_counted() {
        let (mut t, _) = connected(Mode::Capture);
        t.select(vec![lights()]).unwrap();
        // Windows' layout of event 29 runs past the event: the built-in one reads it.
        let b = builtin(UCX, ucx::BULK_STOP_DATA).unwrap();
        let mut tdh = b.clone();
        tdh.fields.iter_mut().find(|f| f.name == "fid_URB_TransferData").unwrap().count =
            crate::etw::schema::Count::Fixed(64);
        let p = done_payload(ucx::BULK_STOP_DATA, LIGHTS, LIGHTS_OUT, 0x9300, &bulk_urb(0, 3, LIGHTS_OUT, 0), &[1, 2, 3]);
        feed_with(&mut t, UCX, ucx::BULK_STOP_DATA, 1_000, p, Layouts { tdh: Some(&tdh), builtin: Some(&b) });
        assert_eq!(t.take_events()[0].data, [1, 2, 3]);
        assert_eq!(t.stats.fallback, 1);
        // Neither fits (the event is cut short): only counted.
        let p = done_payload(ucx::BULK_STOP_DATA, LIGHTS, LIGHTS_OUT, 0x9301, &bulk_urb(0, 3, LIGHTS_OUT, 0), &[1, 2, 3]);
        let cut = Payload::new(8).raw(&p.bytes[..60]);
        feed_with(&mut t, UCX, ucx::BULK_STOP_DATA, 1_100, cut, Layouts { tdh: Some(&tdh), builtin: Some(&b) });
        assert!(all_events(&mut t).is_empty());
        let c = t.stats.events[&(UCX, ucx::BULK_STOP_DATA, 0)];
        assert_eq!((c.count, c.fallback, c.unreadable), (2, 1, 1));
        assert!(t.notes().iter().any(|n| n == "1 USB events couldn't be read"), "{:?}", t.notes());
    }

    #[test]
    fn transfers_whose_buffer_is_an_mdl_are_counted() {
        let (mut t, _) = connected(Mode::Count);
        // TransferBuffer 0, TransferBufferMDL set.
        let mut u = bulk_urb(0, 3, LIGHTS_OUT, 0);
        u.bytes[40..48].fill(0);
        u.bytes[48..56].copy_from_slice(&0xBBBB_u64.to_le_bytes());
        done(&mut t, ucx::BULK_STOP, 10, LIGHTS, LIGHTS_OUT, 0x600, &u, &[]);
        bulk_done(&mut t, 20, KEYBOARD, KEYBOARD_IN, 0x500, 1, 8);
        let _ = t.finish();
        assert_eq!((t.stats.without_data, t.stats.mdl_only), (2, 1));
        let notes = t.data_notes();
        assert!(
            notes.iter().any(|n| n == "1 of the transfers without data gave Windows their buffer as an MDL only"),
            "{notes:?}"
        );
    }

    #[test]
    fn the_summary_says_which_events_came_and_what_they_carried() {
        use crate::etw::PROVIDERS;
        use crate::format::Capture;
        let (mut t, others) = connected(Mode::Capture);
        t.select(vec![lights()]).unwrap();
        done(&mut t, ucx::CONTROL_STOP, 1_000, LIGHTS, 0, 0x9000, &control_urb(4, SET_FEATURE), &[]);
        bulk(&mut t, 1_100, KEYBOARD, KEYBOARD_IN, 0x500, 1, 8, &[0; 8]);
        bulk(&mut t, 1_200, LIGHTS, LIGHTS_OUT, 0x9001, 0, 2, &[0xA0, 0x01]);
        let _ = t.finish();
        let providers = PROVIDERS.iter().map(|p| p.summary(p.then, None)).collect();
        let s = t.summary(providers, 3, 1);
        assert_eq!(s.providers[0].keywords, "0x8181");
        assert_eq!(
            (s.transfers, s.with_data, s.without_data, s.data_bytes, s.events_lost, s.buffers_lost),
            (2, 1, 1, 2, 3, 1)
        );
        let e21 = s.events.iter().find(|e| e.id == 21).unwrap();
        assert_eq!((e21.count, e21.without_data, e21.layout.as_str()), (1, 1, "builtin"));
        // The key press: counted, not sized.
        let e29 = s.events.iter().find(|e| e.id == 29).unwrap();
        assert_eq!((e29.count, e29.other_devices, e29.with_data), (2, 1, 1));
        assert_eq!(e29.max_bytes as usize, 40 + 128 + 6 + 2);
        assert_eq!(others.load(Ordering::Relaxed), 1);
        assert!(s.notes.iter().any(|n| n.starts_with("1 of the 2 transfers that moved data came without it")), "{:?}", s.notes);
        // What the capture page says.
        let mut c = Capture::new("20261211-120000-0001".into(), 0, crate::format::source::ETW);
        c.etw = Some(s);
        let why = c.data_problem().unwrap();
        assert!(
            why.starts_with("1 of the 2 transfers that moved data came without it")
                && why.contains("Events that came: 21 (control transfer done) ×1, 29 (bulk/interrupt transfer done, with data) ×1."),
            "{why}"
        );
    }
}
