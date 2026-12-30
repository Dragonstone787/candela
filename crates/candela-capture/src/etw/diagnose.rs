//! `candela probe capture`: whether Windows' USB tracing works on this PC, for
//! pasting into a bug report. It starts its own trace session for a few seconds
//! (needs administrator rights), counts the USB events that arrive and their sizes,
//! says outright whether the transfers came with their data (and which of the
//! events that carry it came), lists what the trace says is connected and finds
//! each device Candela lists in it. Transfers are only counted: no transfer data
//! is kept, shown or written, and nothing is written anywhere.

use super::track::{Counted, DeviceCount, HubDevice, Pci, Tracker, wants};
use super::{UCX, event_name, keyword, provider_name, ucx};
use crate::devices::UsbDevice;
use crate::format::{EtwLayout, count_of, thousands};
use serde::Serialize;
use std::fmt::Write as _;

/// A provider and how enabling it went.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ProviderState {
    pub name: String,
    pub guid: String,
    pub keywords: String,
    pub keyword_names: Vec<String>,
    pub level: u8,
    pub enabled: bool,
    pub error: Option<String>,
}

/// Events of one kind.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct EventRow {
    pub provider: String,
    pub id: u16,
    pub version: u8,
    pub what: String,
    /// Where its layout came from: Windows (TDH), built in, unknown.
    pub layout: String,
    pub count: u64,
    pub min_bytes: u32,
    pub max_bytes: u32,
    pub average_bytes: u64,
    /// Transfer completions that moved data: with that data, and without it.
    pub with_data: u64,
    pub without_data: u64,
    /// Read with the built-in layout because Windows' own didn't fit.
    pub builtin_fallback: u64,
    pub unreadable: u64,
    /// Completions that said Windows logged their data, which couldn't be read.
    pub data_unread: u64,
}

/// One of the events that carry a transfer's data (22, 25, 28, 29), as it came.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DataEvent {
    pub id: u16,
    pub what: String,
    pub count: u64,
    /// Of them, the ones that came with data, and the ones whose data Windows
    /// logged but couldn't be read.
    pub with_data: u64,
    pub data_unread: u64,
}

/// Whether the transfers came with their data: what a report needs first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TransferData {
    /// Completed transfers, of every device.
    pub transfers: u64,
    /// Of those that moved data: with that data, and without it.
    pub with_data: u64,
    pub without_data: u64,
    pub data_bytes: u64,
    /// Of those without data, the ones whose buffer was an MDL only.
    pub mdl_only: u64,
    /// Longer than what Windows logged (its first 4 KB).
    pub cut: u64,
    /// Completions that came as two events, counted once.
    pub merged: u64,
    /// Events read with the built-in layout because Windows' own didn't fit.
    pub builtin_fallback: u64,
    /// Completions whose data Windows logged and nothing could read.
    pub data_unread: u64,
    /// The events that carry data which came.
    pub data_events: Vec<DataEvent>,
    /// Windows' description of them (names and types).
    pub layouts: Vec<EtwLayout>,
}

impl TransferData {
    /// "none received" or how many transfers it came for.
    pub fn verdict(&self) -> String {
        let moved = self.with_data + self.without_data;
        let unread = count_of(self.data_unread, "event", "events");
        if self.with_data > 0 {
            let unread = if self.data_unread > 0 {
                format!("; Windows' USB tracing sent data in {unread} that Candela couldn't read")
            } else {
                String::new()
            };
            return format!(
                "received for {} of the {} that moved data ({}){unread}",
                thousands(self.with_data),
                count_of(moved, "transfer", "transfers"),
                count_of(self.data_bytes, "byte", "bytes")
            );
        }
        let moved = count_of(moved, "transfer", "transfers");
        if self.without_data > 0 && self.data_unread > 0 {
            format!(
                "none received: {moved} moved data; Windows' USB tracing sent data in {unread}, but Candela couldn't read it"
            )
        } else if self.without_data > 0 {
            format!("none received: {moved} moved data, and Windows' USB tracing logged none of it")
        } else if self.transfers > 0 {
            format!(
                "none received: {} came, and none moved data",
                count_of(self.transfers, "transfer", "transfers")
            )
        } else {
            "none received: no transfers came (use a USB device while this runs: move the mouse, type)".into()
        }
    }
}

/// A device in the trace.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TraceDevice {
    /// Numbered for this report (Windows' handles are kernel addresses).
    pub number: usize,
    /// `vid:pid` when the hub driver described it.
    pub ids: Option<String>,
    pub name: Option<String>,
    pub controller: Option<String>,
    pub port_path: String,
    pub speed: Option<u32>,
    pub endpoints: usize,
    pub transfers: DeviceCount,
}

/// A device Candela lists, and where it is in the trace.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ListedDevice {
    pub ids: String,
    pub product: Option<String>,
    /// From its location path.
    pub controller: Option<String>,
    pub ports: String,
    pub address: u8,
    /// The trace device it is (`number`), when found.
    pub found: Option<usize>,
    pub problem: Option<String>,
}

/// Everything the check found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Diagnosis {
    pub platform: String,
    pub administrator: Option<bool>,
    pub session: String,
    pub started: bool,
    pub start_error: Option<String>,
    pub providers: Vec<ProviderState>,
    /// How long events were counted, after the rundowns.
    pub seconds: u64,
    /// How long each driver took to describe what is connected.
    pub rundown_ucx_ms: Option<u64>,
    pub rundown_hub3_ms: Option<u64>,
    pub events: Vec<EventRow>,
    /// Whether the transfers came with their data.
    pub data: TransferData,
    pub events_lost: Option<u64>,
    pub buffers_lost: Option<u64>,
    pub controllers: Vec<String>,
    pub trace_devices: Vec<TraceDevice>,
    pub listed: Vec<ListedDevice>,
    pub notes: Vec<String>,
}

fn port_text<T: ToString>(p: &[T]) -> String {
    if p.is_empty() {
        "-".into()
    } else {
        p.iter().map(T::to_string).collect::<Vec<_>>().join(".")
    }
}

fn hub_matches(h: &HubDevice, pci: Option<Pci>, path: &[u32]) -> bool {
    !path.is_empty() && h.port_path == path && (h.pci == pci || pci.is_none())
}

impl Diagnosis {
    /// Fills in what the trace saw (after [`Tracker::finish`]) and where
    /// Candela's devices are in it.
    pub fn fill(&mut self, t: &Tracker, listed: &[UsbDevice]) {
        self.events = t
            .stats
            .events
            .iter()
            .map(|(&(p, id, v), c): (&(u128, u16, u8), &Counted)| EventRow {
                provider: provider_name(p).into(),
                id,
                version: v,
                what: event_name(p, id).into(),
                layout: c.source.text().into(),
                count: c.count,
                min_bytes: c.min,
                max_bytes: c.max,
                average_bytes: c.bytes / c.sized().max(1),
                with_data: c.with_data,
                without_data: c.without_data,
                builtin_fallback: c.fallback,
                unreadable: c.unreadable,
                data_unread: c.data_unread,
            })
            .collect();
        let s = &t.stats;
        let mut data_events: Vec<DataEvent> = Vec::new();
        for (&(p, id, _), c) in &s.events {
            if p != UCX || !ucx::WITH_DATA.contains(&id) {
                continue;
            }
            match data_events.iter_mut().find(|e| e.id == id) {
                Some(e) => {
                    e.count += c.count;
                    e.with_data += c.with_data;
                    e.data_unread += c.data_unread;
                }
                None => data_events.push(DataEvent {
                    id,
                    what: ucx::name(id).into(),
                    count: c.count,
                    with_data: c.with_data,
                    data_unread: c.data_unread,
                }),
            }
        }
        self.data = TransferData {
            transfers: s.transfers,
            with_data: s.with_data,
            without_data: s.without_data,
            data_bytes: s.data_bytes,
            mdl_only: s.mdl_only,
            cut: s.cut,
            merged: s.merged,
            builtin_fallback: s.fallback,
            data_unread: t.data_unread(),
            data_events,
            // `run` adds Windows' descriptions, which the trace session has.
            layouts: Vec::new(),
        };
        self.controllers = t.controllers().iter().map(Pci::text).collect();
        // UCX's devices, with the hub driver's description where it has one.
        let mut numbered: Vec<(u64, usize)> = Vec::new();
        let mut used = vec![false; t.hubs().len()];
        for (handle, pci, path, speed) in t.ucx_devices() {
            let hub = t
                .hubs()
                .iter()
                .position(|h| h.handle == handle)
                .or_else(|| t.hubs().iter().position(|h| hub_matches(h, pci, &path)));
            if let Some(i) = hub {
                used[i] = true;
            }
            let hub = hub.map(|i| &t.hubs()[i]);
            let number = self.trace_devices.len() + 1;
            numbered.push((handle, number));
            self.trace_devices.push(TraceDevice {
                number,
                ids: hub.map(|h| format!("{:04x}:{:04x}", h.vid, h.pid)),
                name: hub.map(|h| h.description.clone()),
                controller: pci.map(|p| p.text()),
                port_path: port_text(&path),
                speed: Some(speed),
                endpoints: t.endpoint_count(handle),
                transfers: t.stats.devices.get(&handle).copied().unwrap_or_default(),
            });
        }
        for (h, _) in t.hubs().iter().zip(&used).filter(|(_, u)| !**u) {
            self.trace_devices.push(TraceDevice {
                number: self.trace_devices.len() + 1,
                ids: Some(format!("{:04x}:{:04x}", h.vid, h.pid)),
                name: Some(h.description.clone()),
                controller: h.pci.map(|p| p.text()),
                port_path: port_text(&h.port_path),
                ..Default::default()
            });
        }
        let ws = wants(listed);
        for (d, w) in listed.iter().zip(&ws) {
            let (found, problem) = match t.find(w) {
                Ok(f) => (
                    f.handles
                        .first()
                        .and_then(|h| numbered.iter().find(|(k, _)| k == h))
                        .map(|(_, n)| *n),
                    None,
                ),
                Err(e) => (None, Some(e)),
            };
            self.listed.push(ListedDevice {
                ids: format!("{:04x}:{:04x}", d.vid, d.pid),
                product: d.product.clone(),
                controller: w.pci.map(|(dev, f)| format!("{dev:02x}.{f}")),
                ports: port_text(&d.ports),
                address: d.address,
                found,
                problem,
            });
        }
        self.notes.extend(t.notes());
    }

    /// The report, for people.
    pub fn text(&self) -> String {
        let mut s = String::new();
        let yes = |b: bool| if b { "yes" } else { "no" };
        let _ = writeln!(s, "Candela: device capture check (Windows' own USB tracing)\n");
        if self.platform != "windows" {
            let _ = writeln!(
                s,
                "This check is for Windows. On {} Candela captures with usbmon.",
                self.platform
            );
            return s;
        }
        let _ = writeln!(
            s,
            "Administrator rights: {}",
            self.administrator.map_or("unknown", yes)
        );
        match (&self.start_error, self.started) {
            (Some(e), _) => {
                let _ = writeln!(s, "Trace session {}: didn't start: {e}", self.session);
            }
            (None, true) => {
                let _ = writeln!(s, "Trace session {}: started", self.session);
            }
            (None, false) => {
                let _ = writeln!(s, "Trace session {}: not started", self.session);
            }
        }
        for p in &self.providers {
            let _ = writeln!(
                s,
                "  {} {{{}}}: keywords {} ({}), level {}: {}",
                p.name,
                p.guid,
                p.keywords,
                p.keyword_names.join(", "),
                p.level,
                match &p.error {
                    None if p.enabled => "enabled".to_string(),
                    None => "not enabled".to_string(),
                    Some(e) => format!("not enabled: {e}"),
                }
            );
        }
        if !self.started {
            s.push_str(
                "\nNothing was traced. Run this from a command prompt opened with \"Run as administrator\".\n",
            );
            return s;
        }
        let ms = |v: Option<u64>| v.map_or("never ended".to_string(), |m| format!("{m} ms"));
        let _ = writeln!(
            s,
            "Rundown (what is connected): UCX {}, USBHUB3 {}",
            ms(self.rundown_ucx_ms),
            ms(self.rundown_hub3_ms)
        );
        let _ = writeln!(
            s,
            "\nUSB events in {} s (counts and sizes only, no data):",
            self.seconds
        );
        if self.events.is_empty() {
            s.push_str("  none\n");
        }
        for e in &self.events {
            let mut extra = String::new();
            if e.with_data + e.without_data > 0 {
                let _ = write!(
                    extra,
                    "  with data: {} of {}",
                    e.with_data,
                    e.with_data + e.without_data
                );
            }
            if e.builtin_fallback > 0 {
                let _ = write!(extra, "  read with the built-in layout: {}", e.builtin_fallback);
            }
            if e.unreadable > 0 {
                let _ = write!(extra, "  unreadable: {}", e.unreadable);
            }
            if e.data_unread > 0 {
                let _ = write!(extra, "  data not readable: {}", e.data_unread);
            }
            let _ = writeln!(
                s,
                "  {:<30} {:>3} v{} {:<46} {:>7}  {}-{} bytes (avg {})  layout: {}{extra}",
                e.provider,
                e.id,
                e.version,
                e.what,
                e.count,
                e.min_bytes,
                e.max_bytes,
                e.average_bytes,
                e.layout
            );
        }
        let _ = writeln!(
            s,
            "Events Windows dropped: {}, buffers lost: {}",
            self.events_lost.map_or("unknown".into(), |n| n.to_string()),
            self.buffers_lost.map_or("unknown".into(), |n| n.to_string())
        );
        let data = &self.data;
        let _ = writeln!(s, "\nTransfer data: {}", data.verdict());
        let ids = ucx::WITH_DATA
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let came = if data.data_events.is_empty() {
            "none came".to_string()
        } else {
            data.data_events
                .iter()
                .map(|e| {
                    let unread = if e.data_unread > 0 {
                        format!(", {} not readable", thousands(e.data_unread))
                    } else {
                        String::new()
                    };
                    format!(
                        "{} ({}) ×{}, {} with data{unread}",
                        e.id,
                        e.what,
                        thousands(e.count),
                        thousands(e.with_data)
                    )
                })
                .collect::<Vec<_>>()
                .join("; ")
        };
        let _ = writeln!(s, "  Events that carry data ({ids}): {came}");
        for l in &data.layouts {
            let _ = writeln!(
                s,
                "  Windows' description of event {} v{}: {}",
                l.id, l.version, l.fields
            );
        }
        if data.mdl_only > 0 {
            let _ = writeln!(
                s,
                "  {} of the transfers without data gave Windows their buffer as an MDL only",
                thousands(data.mdl_only)
            );
        }
        if data.cut > 0 {
            let _ = writeln!(
                s,
                "  {} transfers were longer than what Windows logged of them (4 KB)",
                thousands(data.cut)
            );
        }
        if data.merged > 0 {
            let _ = writeln!(
                s,
                "  {} completions came as two events (with and without data) and count once",
                thousands(data.merged)
            );
        }
        if data.builtin_fallback > 0 {
            let _ = writeln!(
                s,
                "  {} events were read with Candela's built-in layout: Windows' own didn't fit",
                thousands(data.builtin_fallback)
            );
        }
        let _ = writeln!(
            s,
            "\nUSB controllers in the trace (PCI): {}",
            if self.controllers.is_empty() {
                "none".to_string()
            } else {
                self.controllers.join(", ")
            }
        );
        s.push_str("Devices in the trace:\n");
        if self.trace_devices.is_empty() {
            s.push_str("  none\n");
        }
        for d in &self.trace_devices {
            let t = d.transfers;
            let _ = writeln!(
                s,
                "  #{:<3} {:<9} {:<32} controller {:<8} ports {:<9} {} endpoints  transfers {} ({} with data, {} without, {} bytes, {} cut at 4 KB, {} on unnamed endpoints)",
                d.number,
                d.ids.as_deref().unwrap_or("?"),
                d.name.as_deref().map_or("(no description)".to_string(), |n| format!("\"{n}\"")),
                d.controller.as_deref().unwrap_or("?"),
                d.port_path,
                d.endpoints,
                t.transfers,
                t.with_data,
                t.without_data,
                t.data_bytes,
                t.cut,
                t.unnamed_endpoint
            );
        }
        s.push_str("\nDevices Candela lists, and where they are in the trace:\n");
        if self.listed.is_empty() {
            s.push_str("  none\n");
        }
        for d in &self.listed {
            let _ = writeln!(
                s,
                "  {:<9} {:<32} controller {:<6} ports {:<9} address {:<3} -> {}",
                d.ids,
                d.product.as_deref().unwrap_or("-"),
                d.controller.as_deref().unwrap_or("?"),
                d.ports,
                d.address,
                match (d.found, &d.problem) {
                    (Some(n), _) => format!("#{n}"),
                    (None, Some(p)) => format!("not found: {p}"),
                    (None, None) => "found, but without a number".into(),
                }
            );
        }
        for n in &self.notes {
            let _ = writeln!(s, "Note: {n}");
        }
        s.push_str("\nNothing was written, and no transfer data was kept or shown.\n");
        s
    }
}

/// A provider's row.
pub fn provider_state(
    guid: u128,
    name: &str,
    keywords: u64,
    level: u8,
    result: &Result<(), String>,
) -> ProviderState {
    ProviderState {
        name: name.into(),
        guid: format!("{guid:032X}"),
        keywords: format!("{keywords:#x}"),
        keyword_names: keyword::names(keywords).into_iter().map(str::to_string).collect(),
        level,
        enabled: result.is_ok(),
        error: result.as_ref().err().cloned(),
    }
}

/// Runs the check: a trace session for `seconds` after the rundowns.
#[cfg(windows)]
pub fn run(seconds: u64) -> Diagnosis {
    use super::track::Mode;
    use super::{PROBE_SESSION, PROVIDERS};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    let mut d = Diagnosis {
        platform: "windows".into(),
        administrator: Some(crate::windows::elevated()),
        session: PROBE_SESSION.into(),
        seconds,
        ..Default::default()
    };
    let listed = match crate::devices::list() {
        Ok(l) => l,
        Err(e) => {
            d.notes.push(format!("listing USB devices: {e}"));
            Vec::new()
        }
    };
    let tracker = Arc::new(Mutex::new(Tracker::new(Mode::Count, Arc::default())));
    let providers: Vec<(u128, &'static str, u64)> =
        PROVIDERS.iter().map(|p| (p.guid, p.name, p.then)).collect();
    match super::trace::Trace::start(PROBE_SESSION, &providers, Arc::clone(&tracker), None) {
        Err(e) => d.start_error = Some(e.to_string()),
        Ok((trace, enabled)) => {
            d.started = true;
            for e in &enabled {
                d.providers.push(provider_state(e.guid, e.name, e.keywords, 5, &e.result));
            }
            let start = Instant::now();
            let deadline = start + Duration::from_secs(3);
            loop {
                let r = tracker.lock().unwrap_or_else(|e| e.into_inner()).rundown;
                let ms = start.elapsed().as_millis() as u64;
                if r.ucx.is_some() && d.rundown_ucx_ms.is_none() {
                    d.rundown_ucx_ms = Some(ms);
                }
                if r.hub3.is_some() && d.rundown_hub3_ms.is_none() {
                    d.rundown_hub3_ms = Some(ms);
                }
                if (r.ucx.is_some() && r.hub3.is_some()) || Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_secs(seconds));
            let end = trace.stop();
            d.events_lost = Some(u64::from(end.events_lost));
            d.buffers_lost = Some(u64::from(end.buffers_lost));
            let mut t = tracker.lock().unwrap_or_else(|e| e.into_inner());
            // Completions still held for a second event are counted now.
            let _ = t.finish();
            d.fill(&t, &listed);
            d.data.layouts = end.layouts;
            return d;
        }
    }
    let t = tracker.lock().unwrap_or_else(|e| e.into_inner());
    d.fill(&t, &listed);
    d
}

/// Runs the check: only Windows has it.
#[cfg(not(windows))]
pub fn run(seconds: u64) -> Diagnosis {
    Diagnosis {
        platform: std::env::consts::OS.into(),
        seconds,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::etw::track::Mode;
    use crate::etw::track::tests::{
        KEYBOARD, KEYBOARD_IN, LIGHTS, LIGHTS_OUT, bulk, bulk_done, connected,
    };
    use crate::etw::{UCX, ucx};

    fn listed() -> Vec<UsbDevice> {
        vec![
            UsbDevice {
                vid: 0x0CF2,
                pid: 0xA102,
                product: Some("UNI HUB".into()),
                bus: "PCIROOT(0)#PCI(1400)#USBROOT(0)".into(),
                address: 7,
                ports: vec![3, 2],
                ..Default::default()
            },
            UsbDevice {
                vid: 0x1B1C,
                pid: 0x0C10,
                product: Some("Commander PRO".into()),
                bus: "PCIROOT(0)#PCI(0201)#USBROOT(0)".into(),
                address: 2,
                ports: vec![5],
                ..Default::default()
            },
        ]
    }

    #[test]
    fn the_report_counts_events_and_finds_devices_without_showing_data() {
        let (mut t, _) = connected(Mode::Count);
        bulk(&mut t, 10, KEYBOARD, KEYBOARD_IN, 0x500, 1, 8, &[0, 0, 0x17, 0, 0, 0, 0, 0]);
        bulk(&mut t, 11, LIGHTS, LIGHTS_OUT, 0x600, 0, 3, &[0xAB, 0xCD, 0xEF]);
        let mut d = Diagnosis {
            platform: "windows".into(),
            administrator: Some(true),
            session: "Candela-USB-Probe".into(),
            started: true,
            seconds: 5,
            rundown_ucx_ms: Some(40),
            rundown_hub3_ms: Some(55),
            events_lost: Some(0),
            buffers_lost: Some(0),
            ..Default::default()
        };
        d.providers.push(provider_state(UCX, "Microsoft-Windows-USB-UCX", 0x8181, 5, &Ok(())));
        let _ = t.finish();
        d.fill(&t, &listed());
        assert_eq!(d.controllers, ["00:14.0", "05:00.0"]);
        assert_eq!(d.trace_devices.len(), 2);
        let lights = d
            .trace_devices
            .iter()
            .find(|x| x.ids.as_deref() == Some("0cf2:a102"))
            .unwrap();
        assert_eq!((lights.port_path.as_str(), lights.endpoints), ("3.2", 2));
        assert_eq!(lights.transfers.transfers, 1);
        assert_eq!(d.listed[0].found, Some(lights.number));
        assert!(d.listed[1].problem.as_deref().unwrap().contains("USB 2"));
        let row = d.events.iter().find(|e| e.id == ucx::BULK_STOP_DATA).unwrap();
        assert_eq!((row.count, row.layout.as_str()), (2, "built in"));
        // 182 and 177 bytes: the head, the URB, the status, the length and the data.
        assert_eq!((row.with_data, row.without_data, row.average_bytes), (2, 0, 179));
        assert_eq!((d.data.with_data, d.data.without_data, d.data.data_bytes), (2, 0, 11));
        assert_eq!(
            d.data.data_events,
            [DataEvent {
                id: 29,
                what: "bulk/interrupt transfer done, with data".into(),
                count: 2,
                with_data: 2,
                data_unread: 0,
            }]
        );
        let text = d.text();
        for want in [
            "Administrator rights: yes",
            "keywords 0x8181 (Default, PartialDataBusTrace, FullDataBusTrace, Rundown)",
            "UCX 40 ms",
            "bulk/interrupt transfer done, with data",
            "with data: 2 of 2",
            "Transfer data: received for 2 of the 2 transfers that moved data (11 bytes)",
            "Events that carry data (22, 25, 28, 29): 29 (bulk/interrupt transfer done, with data) ×2, 2 with data",
            "#1",
            "not found:",
            "no transfer data was kept",
        ] {
            assert!(text.contains(want), "{want} in:\n{text}");
        }
        // Sizes, never bytes: the key code 0x17 and the colours aren't shown.
        assert!(!text.contains("ab cd") && !text.contains("0x17") && !text.contains("abcdef"));
        let json = serde_json::to_string(&d).unwrap();
        assert!(json.contains("\"trace_devices\""));
        assert!(json.contains("\"data\":{\"transfers\":2,\"with_data\":2,\"without_data\":0"));
    }

    #[test]
    fn the_report_says_outright_when_no_transfer_came_with_data() {
        let (mut t, _) = connected(Mode::Count);
        // Only the completions without data (27): an interrupt transfer that read
        // 8 bytes, one that wrote 3.
        bulk_done(&mut t, 10, KEYBOARD, KEYBOARD_IN, 0x500, 1, 8);
        bulk_done(&mut t, 20, LIGHTS, LIGHTS_OUT, 0x600, 0, 3);
        let _ = t.finish();
        let mut d = Diagnosis {
            platform: "windows".into(),
            administrator: Some(true),
            session: "Candela-USB-Probe".into(),
            started: true,
            ..Default::default()
        };
        d.fill(&t, &[]);
        assert_eq!((d.data.with_data, d.data.without_data), (0, 2));
        assert!(d.data.data_events.is_empty());
        let text = d.text();
        for want in [
            "Transfer data: none received: 2 transfers moved data, and Windows' USB tracing logged none of it",
            "Events that carry data (22, 25, 28, 29): none came",
            "with data: 0 of 2",
            "(0 with data, 1 without",
        ] {
            assert!(text.contains(want), "{want} in:\n{text}");
        }
        // Nothing came at all.
        let quiet = Diagnosis::default();
        assert!(quiet.data.verdict().starts_with("none received: no transfers came"));
    }

    #[test]
    fn data_that_came_but_couldnt_be_read_is_told_apart_with_windows_description() {
        use crate::etw::schema::{Cache, builtin};
        use crate::etw::track::tests::{bulk_urb, done_payload, feed_with};
        let (mut t, _) = connected(Mode::Count);
        // Windows names the data of event 29 otherwise, and the event has 4 bytes
        // more than the built-in layout, so neither reads it.
        let mut tdh = builtin(UCX, ucx::BULK_STOP_DATA).unwrap();
        tdh.fields.iter_mut().find(|f| f.name == "fid_URB_TransferData").unwrap().name = "Data".into();
        let mut cache = Cache::default();
        let entry = cache.get(UCX, ucx::BULK_STOP_DATA, 0, || Some(tdh));
        let urb = bulk_urb(1, 8, KEYBOARD_IN, 0);
        let p = done_payload(ucx::BULK_STOP_DATA, KEYBOARD, KEYBOARD_IN, 0x500, &urb, &[0; 8]).u32(1);
        feed_with(&mut t, UCX, ucx::BULK_STOP_DATA, 10, p, entry.layouts());
        let _ = t.finish();
        let mut d = Diagnosis {
            platform: "windows".into(),
            started: true,
            ..Default::default()
        };
        d.fill(&t, &[]);
        d.data.layouts = crate::etw::data_layouts(&cache);
        assert_eq!((d.data.without_data, d.data.data_unread), (1, 1));
        let text = d.text();
        for want in [
            "Transfer data: none received: 1 transfer moved data; Windows' USB tracing sent data in 1 event, but Candela couldn't read it",
            "29 (bulk/interrupt transfer done, with data) ×1, 0 with data, 1 not readable",
            "data not readable: 1",
            "layout: Windows (TDH)",
            "Windows' description of event 29 v0: fid_UcxController pointer, fid_UsbDevice pointer,",
            "fid_URB_TransferDataLength uint16, Data uint8[fid_URB_TransferDataLength]",
        ] {
            assert!(text.contains(want), "{want} in:\n{text}");
        }
        let json = serde_json::to_string(&d).unwrap();
        assert!(json.contains("\"layouts\":[{\"provider\":\"Microsoft-Windows-USB-UCX\",\"id\":29"), "{json}");
    }

    #[test]
    fn without_rights_the_report_says_what_to_do() {
        let d = Diagnosis {
            platform: "windows".into(),
            administrator: Some(false),
            session: "Candela-USB-Probe".into(),
            start_error: Some("Windows lets only administrators trace USB devices".into()),
            ..Default::default()
        };
        let text = d.text();
        assert!(text.contains("Administrator rights: no"));
        assert!(text.contains("didn't start"));
        assert!(text.contains("Run as administrator"));
        let other = Diagnosis {
            platform: "linux".into(),
            ..Default::default()
        };
        assert!(other.text().contains("usbmon"));
    }
}
