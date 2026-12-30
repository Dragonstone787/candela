//! The capture document, `<id>.candela-capture.json`: one JSON object holding the
//! captured devices, the user's labelled steps and the packets, with what the
//! privacy filter dropped as counts. A live capture, an imported pcap file and
//! Candela's own traffic recorder all write it.
//!
//! ```json
//! {
//!   "format": "candela-capture", "version": 1, "id": "20261210-153012-4f2a",
//!   "created": "2026-12-10T15:30:12Z", "started_us": 1796916612000000,
//!   "duration_us": 61234000, "tool": "Candela 0.1.16", "source": "usbpcap",
//!   "platform": "windows", "note": "",
//!   "devices": [{ "vid": "0cf2", "pid": "a102", "name": "UNI HUB SL-INF",
//!                 "vendor": "Lian Li", "bus": 1, "address": 5, "location": "4.2",
//!                 "interfaces": [{ "number": 1, "class": 3, "subclass": 0,
//!                                  "protocol": 0, "endpoints": [130, 2],
//!                                  "collections": [{ "page": 65280, "usage": 1 }] }],
//!                 "private_input": false }],
//!   "steps": [{ "label": "fan 1 → 50 %", "start_us": 1200000, "end_us": 9800000 }],
//!   "packets": [{ "t_us": 1234567, "dev": 0, "type": "control", "ep": 0,
//!                 "dir": "out", "setup": "2109e00301000400", "report": "feature",
//!                 "report_id": 224, "data": "e0200032", "step": 0 }],
//!   "dropped": { "other_devices": 120, "input_reports": 0 }
//! }
//! ```
//!
//! Times are microseconds: `started_us` since the Unix epoch, the others since
//! `started_us`. Packet `data` is the transfer's payload as it crossed the bus
//! (for `"type": "hid"` packets from the recorder: hidapi's buffer, report id first
//! for writes and feature reports). The USB serial number (its string descriptor) is
//! never stored; a serial number the maker's app reads another way, by a feature
//! report or a vendor message, is kept like any other reply.
//!
//! Captures made with Windows' USB tracing also hold `etw` ([`EtwSummary`], since
//! 0.1.19): the keywords asked for, each kind of event that came, and how many
//! transfers came with their data, so a capture without data says why. It is
//! optional: older files have none, and older versions of Candela ignore it.

use crate::hex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// `format` of every capture document.
pub const FORMAT: &str = "candela-capture";
/// The newest `version` this code writes and reads. Older versions keep reading;
/// newer ones are refused rather than half understood.
pub const VERSION: u32 = 1;
/// The file name ending of capture documents.
pub const EXTENSION: &str = ".candela-capture.json";
/// Most devices in one capture.
pub const MAX_DEVICES: usize = 64;
/// Most steps in one capture.
pub const MAX_STEPS: usize = 1000;
/// Longest step label and note, in characters.
pub const MAX_LABEL: usize = 200;
pub const MAX_NOTE: usize = 2000;
/// Most kinds of event in a capture's summary of Windows' USB tracing.
pub const MAX_ETW_EVENTS: usize = 4096;

/// Where a capture's traffic came from (`Capture::source`).
pub mod source {
    /// Windows, its own USB tracing (ETW).
    pub const ETW: &str = "etw";
    /// Windows, USBPcap's capture devices (older captures).
    pub const USBPCAP: &str = "usbpcap";
    /// Linux, usbmon.
    pub const USBMON: &str = "usbmon";
    /// Candela's own HID traffic (the recorder).
    pub const CANDELA: &str = "candela";
    /// A pcap or pcapng file.
    pub const IMPORT: &str = "import";
}

/// A capture document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Capture {
    /// Always [`FORMAT`].
    pub format: String,
    pub version: u32,
    pub id: String,
    /// When the capture started, RFC 3339 UTC.
    pub created: String,
    /// When the capture started, microseconds since the Unix epoch; every other time
    /// counts from here.
    pub started_us: i64,
    #[serde(default)]
    pub duration_us: i64,
    /// The program that wrote it, `"Candela 0.1.16"`.
    #[serde(default)]
    pub tool: String,
    /// See [`source`].
    pub source: String,
    /// `"windows"`, `"linux"`, … where it was captured.
    #[serde(default)]
    pub platform: String,
    /// The user's words about it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub devices: Vec<CaptureDevice>,
    #[serde(default)]
    pub steps: Vec<Step>,
    #[serde(default)]
    pub packets: Vec<Packet>,
    #[serde(default)]
    pub dropped: Dropped,
    /// What the capture should say about itself ("a device like X re-connected and
    /// wasn't captured").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// How Windows' USB tracing went (captures it made).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etw: Option<EtwSummary>,
}

/// How Windows' USB tracing went during a capture: what was asked for and what
/// came. Counts only: no data of any device, and nothing of the devices that
/// weren't selected but how many of their events came.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtwSummary {
    /// The providers and their keywords.
    #[serde(default)]
    pub providers: Vec<EtwProvider>,
    /// Each kind of event that came, by provider, id and version.
    #[serde(default)]
    pub events: Vec<EtwEvent>,
    /// The selected devices' completed transfers.
    #[serde(default)]
    pub transfers: u64,
    /// Of them, the ones that moved data: with that data, and without it (Windows
    /// logged the transfer but not its bytes).
    #[serde(default)]
    pub with_data: u64,
    #[serde(default)]
    pub without_data: u64,
    /// The bytes of data that came.
    #[serde(default)]
    pub data_bytes: u64,
    /// Of the transfers without data, the ones whose buffer was given as an MDL only.
    #[serde(default)]
    pub mdl_only: u64,
    /// Transfers longer than what Windows logged of them (only the first part kept).
    #[serde(default)]
    pub cut: u64,
    /// Second events Windows logged for a completion (with and without data, or
    /// with part and all of it), merged into its one packet.
    #[serde(default)]
    pub merged: u64,
    /// Transfers on endpoints Windows didn't name, left out.
    #[serde(default)]
    pub unnamed_endpoint: u64,
    /// Events that couldn't be read.
    #[serde(default)]
    pub unreadable: u64,
    /// Events read with Candela's built-in layout because Windows' own didn't fit.
    #[serde(default)]
    pub builtin_fallback: u64,
    /// Completions whose event said Windows logged their data, which neither
    /// Windows' layout nor the built-in one could read.
    #[serde(default)]
    pub data_unread: u64,
    /// Windows' own description of the events that carry data, as they came.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<EtwLayout>,
    /// Events and buffers Windows dropped (its buffers were full).
    #[serde(default)]
    pub events_lost: u64,
    #[serde(default)]
    pub buffers_lost: u64,
    /// What the tracing had to say: about the transfers without data, then the
    /// capture's own `notes` from it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// A provider of Windows' USB tracing and how it was enabled.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtwProvider {
    /// `"Microsoft-Windows-USB-UCX"`.
    pub name: String,
    /// The keywords while the selected devices were looked for, then while
    /// capturing (`"0x8181"`), with the latter's names.
    #[serde(default)]
    pub keywords_first: String,
    #[serde(default)]
    pub keywords: String,
    #[serde(default)]
    pub keyword_names: Vec<String>,
    /// Why Windows refused it, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Windows' own description of an event (TDH): its fields' names and types,
/// nothing of any event's values.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtwLayout {
    pub provider: String,
    pub id: u16,
    #[serde(default)]
    pub version: u8,
    /// "fid_UcxController pointer, …, fid_URB_TransferData
    /// uint8[fid_URB_TransferDataLength]".
    #[serde(default)]
    pub fields: String,
}

/// Events of one kind.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtwEvent {
    pub provider: String,
    pub id: u16,
    #[serde(default)]
    pub version: u8,
    /// What it is (`"control transfer done, with data"`).
    #[serde(default)]
    pub what: String,
    pub count: u64,
    /// Of them, transfers of devices that weren't selected: only counted.
    #[serde(default)]
    pub other_devices: u64,
    /// The payload sizes of the rest, in bytes.
    #[serde(default)]
    pub min_bytes: u32,
    #[serde(default)]
    pub max_bytes: u32,
    /// Completions of the selected devices that moved data: with it, without it.
    #[serde(default)]
    pub with_data: u64,
    #[serde(default)]
    pub without_data: u64,
    /// Where its layout came from: `tdh` (Windows' own), `builtin`, `none`.
    #[serde(default)]
    pub layout: String,
    /// Read with the built-in layout because Windows' didn't fit.
    #[serde(default)]
    pub builtin_fallback: u64,
    #[serde(default)]
    pub unreadable: u64,
    /// Completions that said Windows logged their data, which couldn't be read.
    #[serde(default)]
    pub data_unread: u64,
}

impl EtwEvent {
    /// The selected devices' events of this kind.
    pub fn own(&self) -> u64 {
        self.count.saturating_sub(self.other_devices)
    }
}

/// UCX's transfer completions (control, control EX, bulk or interrupt; with and
/// without data): the events a capture's packets come from.
pub const ETW_COMPLETIONS: [u16; 7] = [21, 22, 24, 25, 27, 28, 29];

impl EtwSummary {
    /// The completions of the selected devices that came, by event id over all
    /// versions: `(id, what, count)`.
    pub fn completions(&self) -> Vec<(u16, String, u64)> {
        let mut out: Vec<(u16, String, u64)> = Vec::new();
        for e in &self.events {
            if !e.provider.ends_with("-UCX") || !ETW_COMPLETIONS.contains(&e.id) || e.own() == 0 {
                continue;
            }
            match out.iter_mut().find(|(id, ..)| *id == e.id) {
                Some(o) => o.2 += e.own(),
                None => out.push((e.id, e.what.clone(), e.own())),
            }
        }
        out.sort_by_key(|(id, ..)| *id);
        out
    }

    /// The completions that came, in words: "21 (control transfer done) ×1,003,
    /// 27 (bulk/interrupt transfer done) ×1,598"; empty when none did.
    pub fn completions_text(&self) -> String {
        self.completions()
            .iter()
            .map(|(id, what, n)| format!("{id} ({what}) ×{}", thousands(*n)))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The words for transfers that came without their data, lower case: "none of
/// the 1,003 transfers that moved data came with it", "the transfer that moved
/// data came without it", "12 of the 1,414 transfers that moved data came without
/// it".
pub fn without_data_text(with: u64, without: u64) -> String {
    match (with, without) {
        (0, 1) => "the transfer that moved data came without it".into(),
        (0, n) => format!("none of the {} transfers that moved data came with it", thousands(n)),
        (w, n) => format!(
            "{} of the {} transfers that moved data came without it",
            thousands(n),
            thousands(w + n)
        ),
    }
}

/// `text` with a capital first letter.
fn sentence(text: &str) -> String {
    let mut c = text.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// How to find out why Windows' USB tracing brought no data.
pub const PROBE_HINT: &str = "run `candela probe capture` in a command prompt opened with \"Run as administrator\" and attach what it prints to an issue";

/// A count and what it counts: "1 event", "1,003 events".
pub fn count_of(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", thousands(n), if n == 1 { one } else { many })
}

/// A count with thousands separators: `1,003`.
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// One captured device.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CaptureDevice {
    #[serde(with = "hex::serde_id")]
    pub vid: u16,
    #[serde(with = "hex::serde_id")]
    pub pid: u16,
    /// Candela's name for it (the product catalogue), else its USB product string.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub vendor: String,
    /// The USB strings, as the device reports them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    /// Its port chain, `"4.2"` (root hub port 4, then port 2 of a hub).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// The bus (USBPcap: the root hub, usbmon: the bus number) and the device's
    /// address on it during the capture (0 for the recorder).
    #[serde(default)]
    pub bus: u16,
    #[serde(default)]
    pub address: u16,
    #[serde(default)]
    pub interfaces: Vec<Interface>,
    /// Raw descriptors, when known: Wireshark needs them to decode the packets.
    #[serde(default, skip_serializing_if = "Descriptors::is_empty")]
    pub descriptors: Descriptors,
    /// A keyboard, keypad, mouse or other pointing device: its input reports are
    /// not captured (see [`crate::privacy`]).
    #[serde(default)]
    pub private_input: bool,
    /// The Candela driver for it, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<String>,
}

/// One USB interface of a device.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Interface {
    pub number: u8,
    pub class: u8,
    #[serde(default)]
    pub subclass: u8,
    #[serde(default)]
    pub protocol: u8,
    /// Endpoint addresses (bit 7 set: IN), of every alternate setting.
    #[serde(default)]
    pub endpoints: Vec<u8>,
    /// HID top-level collections, from the report descriptor or the system's list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<Collection>,
    /// Whether the reports are numbered (`Some` once the report descriptor is known).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_ids: Option<bool>,
}

/// A HID top-level collection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    /// Usage page and usage, such as 0x0001/0x0006 (Generic Desktop, Keyboard) or
    /// 0xFF00/0x0001 (vendor-defined).
    pub page: u16,
    pub usage: u16,
    /// Report ids of its input reports (empty: unknown, or no numbered reports).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub input_ids: Vec<u8>,
}

/// Raw descriptors of a device.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Descriptors {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "hex::serde_opt_bytes"
    )]
    pub device: Option<Vec<u8>>,
    /// The active configuration with its interface, endpoint and HID descriptors.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "hex::serde_opt_bytes"
    )]
    pub configuration: Option<Vec<u8>>,
    /// HID report descriptors by interface number.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", with = "hex_map")]
    pub reports: BTreeMap<u8, Vec<u8>>,
}

impl Descriptors {
    pub fn is_empty(&self) -> bool {
        self.device.is_none() && self.configuration.is_none() && self.reports.is_empty()
    }
}

/// Serde for `BTreeMap<u8, Vec<u8>>` as `{"1": "hex"}`.
mod hex_map {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;

    pub fn serialize<S: Serializer>(map: &BTreeMap<u8, Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
        let text: BTreeMap<String, String> = map
            .iter()
            .map(|(k, v)| (k.to_string(), crate::hex::encode(v)))
            .collect();
        text.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<u8, Vec<u8>>, D::Error> {
        let text = BTreeMap::<String, String>::deserialize(d)?;
        text.into_iter()
            .map(|(k, v)| {
                let k: u8 = k.parse().map_err(|_| {
                    serde::de::Error::custom(format!("not an interface number: {k:?}"))
                })?;
                let v = crate::hex::decode(&v).map_err(serde::de::Error::custom)?;
                Ok((k, v))
            })
            .collect()
    }
}

/// A labelled step: what the user changed in the maker's app ("fan 1 → 50 %").
/// It spans `start_us <= t < end_us`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub label: String,
    pub start_us: i64,
    pub end_us: i64,
}

/// The kind of a transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Control,
    Interrupt,
    Bulk,
    Isochronous,
    /// A HID report as Candela's recorder saw it (hidapi level, no USB details).
    Hid,
}

/// Which way data went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dir {
    /// Host to device.
    Out,
    /// Device to host.
    In,
}

/// What a packet is in HID terms, when it is a HID report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Report {
    Input,
    Output,
    Feature,
}

/// One transfer of a captured device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Packet {
    /// When it went (OUT) or arrived (IN), microseconds since the capture started.
    pub t_us: i64,
    /// Index into `devices`.
    pub dev: u16,
    #[serde(rename = "type")]
    pub kind: Kind,
    /// Endpoint number 0..=15 (not for `hid` packets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ep: Option<u8>,
    pub dir: Dir,
    /// The 8-byte setup packet of a control transfer.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "hex::serde_setup"
    )]
    pub setup: Option<[u8; 8]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<Report>,
    /// The HID report id, when known (0: the device doesn't number its reports).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_id: Option<u8>,
    #[serde(with = "hex::serde_bytes")]
    pub data: Vec<u8>,
    /// Index into `steps`; none outside every step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<u32>,
    /// How it ended when not as planned: `"stall"`, `"cancelled"`, `"error …"`,
    /// `"incomplete"` (the capture stopped first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Observe-only: what Candela would have sent, not sent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dry: bool,
}

/// What the privacy filter (and the size limit) dropped, as counts of transfers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dropped {
    /// Transfers of devices that weren't selected.
    #[serde(default)]
    pub other_devices: u64,
    /// Input reports of keyboards, keypads, mice and other pointing devices.
    #[serde(default)]
    pub input_reports: u64,
    /// Input of devices whose descriptors are unknown (so Candela can't tell whether
    /// they are keyboards or mice).
    #[serde(default)]
    pub unknown_input: u64,
    /// Audio, video, storage and other media data (isochronous streams, mass-storage
    /// and similar interfaces): of no use for settings, and private.
    #[serde(default)]
    pub media: u64,
    /// Transfers after the capture reached its size limit.
    #[serde(default)]
    pub over_limit: u64,
}

impl Dropped {
    pub fn total(&self) -> u64 {
        self.other_devices + self.input_reports + self.unknown_input + self.media + self.over_limit
    }
}

impl Capture {
    /// An empty document.
    pub fn new(id: String, started_us: i64, source: &str) -> Self {
        Self {
            format: FORMAT.into(),
            version: VERSION,
            id,
            created: crate::time::rfc3339(started_us),
            started_us,
            duration_us: 0,
            tool: String::new(),
            source: source.into(),
            platform: std::env::consts::OS.into(),
            note: String::new(),
            devices: Vec::new(),
            steps: Vec::new(),
            packets: Vec::new(),
            dropped: Dropped::default(),
            notes: Vec::new(),
            etw: None,
        }
    }

    /// Reads a document, checking that it is one and that it hangs together (packets
    /// name existing devices and steps). The caller limits the text's size.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let probe: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
        if probe.get("format").and_then(|f| f.as_str()) != Some(FORMAT) {
            return Err(format!(
                "not a Candela capture (\"format\" isn't \"{FORMAT}\")"
            ));
        }
        match probe.get("version").and_then(|v| v.as_u64()) {
            Some(v) if v >= 1 && v <= u64::from(VERSION) => {}
            Some(v) => {
                return Err(format!(
                    "capture format version {v}: this Candela reads up to {VERSION}"
                ));
            }
            None => return Err("no capture format version".into()),
        }
        let capture: Capture =
            serde_json::from_value(probe).map_err(|e| format!("not a valid capture: {e}"))?;
        capture.check()?;
        Ok(capture)
    }

    /// Whether the document hangs together.
    pub fn check(&self) -> Result<(), String> {
        if !crate::time::valid_id(&self.id) {
            return Err(format!("invalid capture id {:?}", self.id));
        }
        if self.devices.len() > MAX_DEVICES {
            return Err(format!(
                "{} devices (at most {MAX_DEVICES})",
                self.devices.len()
            ));
        }
        if self.steps.len() > MAX_STEPS {
            return Err(format!("{} steps (at most {MAX_STEPS})", self.steps.len()));
        }
        if let Some(e) = &self.etw
            && (e.events.len() > MAX_ETW_EVENTS
                || e.providers.len() > 16
                || e.notes.len() > 100
                || e.layouts.len() > 64
                || e.layouts.iter().any(|l| l.fields.len() > 16_384))
        {
            return Err("its summary of Windows' USB tracing is too large".into());
        }
        for (i, p) in self.packets.iter().enumerate() {
            if usize::from(p.dev) >= self.devices.len() {
                return Err(format!(
                    "packet {i} names device {}, but there are {}",
                    p.dev,
                    self.devices.len()
                ));
            }
            if p.step.is_some_and(|s| s as usize >= self.steps.len()) {
                return Err(format!("packet {i} names a step that doesn't exist"));
            }
            if p.ep.is_some_and(|e| e > 15) {
                return Err(format!("packet {i}: endpoint number above 15"));
            }
        }
        Ok(())
    }

    /// When the transfers came without their data: what happened, in words, for
    /// the capture page, its list and the issue text. `None` when data came, or no
    /// transfer moved any. A capture with a summary of Windows' USB tracing is
    /// judged by it (which knows each transfer's length); others by their packets:
    /// none carries data although their kind or setup packet says data moved.
    pub fn data_problem(&self) -> Option<String> {
        if let Some(e) = &self.etw {
            if e.without_data == 0 {
                return None;
            }
            let events = e.completions_text();
            let came = if events.is_empty() {
                String::new()
            } else {
                format!(" Events that came: {events}.")
            };
            let mdl = if e.mdl_only > 0 {
                format!(
                    " {} of them gave Windows their buffer as an MDL only.",
                    thousands(e.mdl_only)
                )
            } else {
                String::new()
            };
            let first = sentence(&without_data_text(e.with_data, e.without_data));
            return Some(if e.data_unread > 0 {
                format!(
                    "{first}: Windows' USB tracing sent data in {} that Candela couldn't read.{came}{mdl} To see why, {PROBE_HINT}.",
                    count_of(e.data_unread, "event", "events")
                )
            } else if e.with_data == 0 {
                format!(
                    "{first}: Windows' USB tracing logged each transfer but not its bytes.{came}{mdl} To see why, {PROBE_HINT}."
                )
            } else {
                format!("{first}: Windows' USB tracing didn't log their bytes.{came}{mdl}")
            });
        }
        let (mut with, mut without) = (0u64, 0u64);
        for p in &self.packets {
            // Failed transfers move nothing; the recorder's reports always hold data.
            if p.kind == Kind::Hid || p.status.is_some() {
                continue;
            }
            if !p.data.is_empty() {
                with += 1;
            } else if p.setup.is_none_or(|s| u16::from_le_bytes([s[6], s[7]]) > 0) {
                without += 1;
            }
        }
        if with > 0 || without == 0 {
            return None;
        }
        let first = sentence(&without_data_text(0, without));
        Some(if self.source == source::ETW {
            format!(
                "{first}: Windows' USB tracing logged each transfer but not its bytes. This capture doesn't say which events came (Candela didn't record that yet when it was made): capture again, and if the data is still missing, {PROBE_HINT}."
            )
        } else {
            format!("{first}: the capture holds only their headers.")
        })
    }

    /// The document as saved: indented, with one packet per line (a long capture
    /// stays readable and compact).
    pub fn to_json(&self) -> String {
        let head = Capture {
            packets: Vec::new(),
            ..self.clone()
        };
        let Ok(text) = serde_json::to_string_pretty(&head) else {
            return String::new();
        };
        if self.packets.is_empty() {
            return text;
        }
        let mut lines = String::from("\"packets\": [\n");
        for (i, p) in self.packets.iter().enumerate() {
            lines.push_str("    ");
            lines.push_str(&serde_json::to_string(p).unwrap_or_default());
            lines.push_str(if i + 1 < self.packets.len() {
                ",\n"
            } else {
                "\n"
            });
        }
        lines.push_str("  ]");
        // Quotes inside strings are escaped, so this is only ever the key itself.
        text.replacen("\"packets\": []", &lines, 1)
    }
}

/// Cuts `text` to `max` characters (trimmed).
pub fn clip(text: &str, max: usize) -> String {
    let t: String = text.trim().chars().take(max).collect();
    t.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> Capture {
        let mut c = Capture::new(
            "20261210-153012-4f2a".into(),
            1_796_916_612_000_000,
            source::USBPCAP,
        );
        c.tool = "Candela test".into();
        c.devices.push(CaptureDevice {
            vid: 0x0cf2,
            pid: 0xa102,
            name: "UNI HUB SL-INF".into(),
            vendor: "Lian Li".into(),
            bus: 1,
            address: 5,
            interfaces: vec![Interface {
                number: 1,
                class: 3,
                endpoints: vec![0x82, 0x02],
                collections: vec![Collection {
                    page: 0xFF00,
                    usage: 1,
                    input_ids: vec![],
                }],
                ..Default::default()
            }],
            descriptors: Descriptors {
                device: Some(vec![18, 1, 0, 2]),
                reports: [(1u8, vec![0x06, 0x00, 0xFF])].into(),
                ..Default::default()
            },
            ..Default::default()
        });
        c.steps.push(Step {
            label: "fan 1 → 50 %".into(),
            start_us: 1_000_000,
            end_us: 9_000_000,
        });
        c.packets.push(Packet {
            t_us: 1_234_567,
            dev: 0,
            kind: Kind::Control,
            ep: Some(0),
            dir: Dir::Out,
            setup: Some([0x21, 0x09, 0xE0, 0x03, 0x01, 0x00, 0x04, 0x00]),
            report: Some(Report::Feature),
            report_id: Some(0xE0),
            data: vec![0xE0, 0x20, 0x00, 0x32],
            step: Some(0),
            status: None,
            dry: false,
        });
        c.dropped.other_devices = 3;
        c
    }

    #[test]
    fn documents_round_trip_and_are_checked() {
        let c = sample();
        let text = c.to_json();
        assert!(
            text.contains("\"vid\": \"0cf2\"") && text.contains("\"type\":\"control\""),
            "{text}"
        );
        assert!(
            text.contains("\n    {\"t_us\":1234567,\"dev\":0,\"type\":\"control\""),
            "one packet per line: {text}"
        );
        assert!(text.contains("\"setup\":\"2109e00301000400\""), "{text}");
        assert!(text.contains("\"reports\": {\n"), "{text}");
        assert!(!text.contains("serial"));
        assert_eq!(Capture::from_json(&text).unwrap(), c);

        let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
        v["version"] = 2.into();
        assert!(
            Capture::from_json(&v.to_string())
                .unwrap_err()
                .contains("version 2")
        );
        v["version"] = 1.into();
        v["format"] = "something".into();
        assert!(
            Capture::from_json(&v.to_string())
                .unwrap_err()
                .contains("not a Candela capture")
        );
        v["format"] = FORMAT.into();
        v["packets"][0]["dev"] = 4.into();
        assert!(
            Capture::from_json(&v.to_string())
                .unwrap_err()
                .contains("device 4")
        );
        v["packets"][0]["dev"] = 0.into();
        v["packets"][0]["step"] = 3.into();
        assert!(Capture::from_json(&v.to_string()).is_err());
        v["packets"][0]["step"] = 0.into();
        v["id"] = "../../x".into();
        assert!(
            Capture::from_json(&v.to_string())
                .unwrap_err()
                .contains("invalid capture id")
        );
        assert!(Capture::from_json("[]").is_err());
        assert!(Capture::from_json("{").is_err());
    }

    #[test]
    fn older_minimal_documents_load() {
        let text = r#"{"format":"candela-capture","version":1,"id":"x1","created":"","started_us":0,
            "source":"import","devices":[{"vid":"1b1c","pid":"0c1e"}],
            "packets":[{"t_us":5,"dev":0,"type":"interrupt","ep":1,"dir":"out","data":"00ff"}]}"#;
        let c = Capture::from_json(text).unwrap();
        assert_eq!(c.packets[0].data, [0x00, 0xFF]);
        assert_eq!(c.dropped, Dropped::default());
        assert!(c.steps.is_empty() && c.devices[0].interfaces.is_empty());
    }

    /// An ETW capture like the one 0.1.19-beta.1 made: setup packets and timing,
    /// no data, no summary of the tracing.
    fn without_data() -> Capture {
        let mut c = sample();
        c.source = source::ETW.into();
        let p = c.packets[0].clone();
        c.packets = vec![
            Packet { data: vec![], ..p.clone() },
            Packet {
                kind: Kind::Bulk,
                setup: None,
                report: None,
                report_id: None,
                data: vec![],
                ..p.clone()
            },
            // A control transfer without a data stage, and a stalled one: no data
            // to expect.
            Packet {
                setup: Some([0x21, 0x0A, 0, 0, 0, 0, 0, 0]),
                data: vec![],
                ..p.clone()
            },
            Packet {
                status: Some("stall".into()),
                data: vec![],
                ..p
            },
        ];
        c
    }

    #[test]
    fn a_capture_without_data_says_so() {
        let mut c = without_data();
        let why = c.data_problem().unwrap();
        assert!(why.starts_with("None of the 2 transfers that moved data came with it"), "{why}");
        assert!(why.contains("doesn't say which events came") && why.contains("candela probe capture"), "{why}");
        // Another source: no advice about Windows.
        c.source = source::IMPORT.into();
        assert!(c.data_problem().unwrap().contains("only their headers"));
        // One packet with data: fine.
        c.packets[1].data = vec![1];
        assert_eq!(c.data_problem(), None);
        assert_eq!(sample().data_problem(), None);
        // The recorder's reports and an empty capture say nothing.
        let mut empty = sample();
        empty.packets.clear();
        assert_eq!(empty.data_problem(), None);
    }

    #[test]
    fn the_summary_of_windows_tracing_round_trips_and_names_the_events() {
        let event = |id: u16, what: &str, count: u64, others: u64| EtwEvent {
            provider: "Microsoft-Windows-USB-UCX".into(),
            id,
            version: 1,
            what: what.into(),
            count,
            other_devices: others,
            layout: "tdh".into(),
            ..Default::default()
        };
        let mut c = without_data();
        c.etw = Some(EtwSummary {
            providers: vec![EtwProvider {
                name: "Microsoft-Windows-USB-UCX".into(),
                keywords_first: "0x8001".into(),
                keywords: "0x8181".into(),
                keyword_names: ["Default", "PartialDataBusTrace", "FullDataBusTrace", "Rundown"]
                    .map(String::from)
                    .to_vec(),
                error: None,
            }],
            events: vec![
                event(21, "control transfer done", 1003, 0),
                event(27, "bulk/interrupt transfer done", 262_140 + 1598, 262_140),
                event(29, "bulk/interrupt transfer done, with data", 500, 500),
                event(5, "device (rundown)", 9, 0),
            ],
            transfers: 2601,
            without_data: 2601,
            notes: vec!["n".into()],
            ..Default::default()
        });
        let text = c.to_json();
        assert!(text.contains("\"etw\": {") && text.contains("\"keywords\": \"0x8181\""), "{text}");
        assert_eq!(Capture::from_json(&text).unwrap(), c);
        let why = c.data_problem().unwrap();
        assert!(why.starts_with("None of the 2,601 transfers"), "{why}");
        assert!(
            why.contains("Events that came: 21 (control transfer done) ×1,003, 27 (bulk/interrupt transfer done) ×1,598."),
            "other devices' events and the ones that aren't completions are left out: {why}"
        );
        assert!(why.contains("candela probe capture"), "{why}");
        // Some came with data.
        let e = c.etw.as_mut().unwrap();
        e.with_data = 7;
        e.without_data = 3;
        e.mdl_only = 3;
        let why = c.data_problem().unwrap();
        assert!(why.starts_with("3 of the 10 transfers that moved data came without it"), "{why}");
        assert!(why.contains("MDL") && !why.contains("probe"), "{why}");
        c.etw.as_mut().unwrap().without_data = 0;
        assert_eq!(c.data_problem(), None, "the summary knows better than the packets");
        // Data Windows sent that Candela couldn't read: said so, and the probe asked for.
        let e = c.etw.as_mut().unwrap();
        e.without_data = 3;
        e.data_unread = 3;
        let why = c.data_problem().unwrap();
        assert!(
            why.contains("sent data in 3 events that Candela couldn't read") && why.contains("probe"),
            "{why}"
        );
        // Windows' description of the events that carry data round-trips.
        c.etw.as_mut().unwrap().layouts = vec![EtwLayout {
            provider: "Microsoft-Windows-USB-UCX".into(),
            id: 29,
            version: 1,
            fields: "fid_URB_TransferData binary length fid_URB_TransferDataLength out 15".into(),
        }];
        assert_eq!(Capture::from_json(&c.to_json()).unwrap(), c);
        // Too large a summary is refused.
        c.etw.as_mut().unwrap().layouts[0].fields = "x".repeat(16_385);
        assert!(c.check().unwrap_err().contains("too large"));
        c.etw.as_mut().unwrap().layouts.clear();
        c.etw.as_mut().unwrap().events = vec![EtwEvent::default(); MAX_ETW_EVENTS + 1];
        assert!(c.check().unwrap_err().contains("too large"));
    }

    #[test]
    fn files_with_fields_this_version_doesnt_know_still_load() {
        // What an older Candela does with `etw`, and this one with a later field.
        let text = r#"{"format":"candela-capture","version":1,"id":"x1","created":"","started_us":0,
            "source":"etw","devices":[],"etw":{"events":[{"provider":"p","id":1,"count":2,"later":true}]},
            "something_later":{"a":1}}"#;
        let c = Capture::from_json(text).unwrap();
        assert_eq!(c.etw.unwrap().events[0].count, 2);
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(262_140), "262,140");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!((count_of(1, "event", "events"), count_of(1003, "event", "events")), ("1 event".into(), "1,003 events".into()));
    }

    #[test]
    fn clipping() {
        assert_eq!(clip("  fan 1 → 50 %  ", 200), "fan 1 → 50 %");
        assert_eq!(clip("abcdef", 3), "abc");
        assert_eq!(clip("ab  cd", 3), "ab");
    }
}
