//! Reading what the operating system logs about a GPU fault or driver reset
//! (description 4.1, 4.2): Linux kernel log records (`/dev/kmsg`), DRM uevents,
//! and Windows System events as Windows renders them (XML). Parsing only: the
//! watchers that read them are in `watch.rs`.
//!
//! Matched by form, never by localised text: Windows events by provider and id,
//! kernel lines by the driver's own words, which are not translated.

use serde::{Deserialize, Serialize};

/// The three vendors whose resets the logs name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    Nvidia,
    Amd,
    Intel,
}

impl Vendor {
    pub fn pci_id(self) -> u16 {
        match self {
            Vendor::Nvidia => 0x10de,
            Vendor::Amd => 0x1002,
            Vendor::Intel => 0x8086,
        }
    }

    pub fn of_pci(id: u32) -> Option<Self> {
        match id {
            0x10de => Some(Vendor::Nvidia),
            0x1002 => Some(Vendor::Amd),
            0x8086 => Some(Vendor::Intel),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Vendor::Nvidia => "NVIDIA",
            Vendor::Amd => "AMD",
            Vendor::Intel => "Intel",
        }
    }
}

/// A PCI address as the logs write it: the function is missing in NVIDIA's
/// newer Xid lines (`PCI:0000:01:00`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PciAddr {
    pub domain: u32,
    pub bus: u8,
    pub device: u8,
    pub function: Option<u8>,
}

impl PciAddr {
    /// `0000:03:00.0`, `00000000:00:1B.0` (NVML), `0000:01:00` (Xid), `01:00.0`:
    /// compared as numbers, never as text (description 3.3).
    pub fn parse(s: &str) -> Option<PciAddr> {
        let s = s.trim();
        let (rest, function) = match s.rsplit_once('.') {
            Some((r, f)) => (r, Some(u8::from_str_radix(f, 16).ok()?)),
            None => (s, None),
        };
        let parts: Vec<&str> = rest.split(':').collect();
        let (domain, bus, device) = match parts.as_slice() {
            [d, b, v] => (u32::from_str_radix(d, 16).ok()?, *b, *v),
            [b, v] => (0, *b, *v),
            _ => return None,
        };
        if bus.len() > 2 || device.len() > 2 || bus.is_empty() || device.is_empty() {
            return None;
        }
        Some(PciAddr {
            domain,
            bus: u8::from_str_radix(bus, 16).ok()?,
            device: u8::from_str_radix(device, 16).ok()?,
            function,
        })
    }

    /// Whether two addresses name the same device; a missing function matches
    /// any.
    pub fn same(&self, other: &PciAddr) -> bool {
        self.domain == other.domain
            && self.bus == other.bus
            && self.device == other.device
            && (self.function.is_none() || other.function.is_none() || self.function == other.function)
    }
}

impl std::fmt::Display for PciAddr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04x}:{:02x}:{:02x}", self.domain, self.bus, self.device)?;
        if let Some(func) = self.function {
            write!(f, ".{func}")?;
        }
        Ok(())
    }
}

/// One `/dev/kmsg` record (the kernel's ABI document; description 4.2).
#[derive(Clone, Debug, PartialEq)]
pub struct KmsgRecord {
    pub priority: u8,
    pub facility: u32,
    pub seq: u64,
    /// Microseconds since boot (monotonic).
    pub usec: u64,
    pub continuation: bool,
    pub text: String,
    /// The `KEY=value` lines after the text.
    pub props: Vec<(String, String)>,
}

impl KmsgRecord {
    pub fn seconds(&self) -> f64 {
        self.usec as f64 / 1e6
    }
}

/// Undoes the record's `\xNN` escapes.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && b.get(i + 1) == Some(&b'x')
            && let Some(v) = s.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 4;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parses one record as one `read()` returns it: `prefix,seq,usec,flags[,…];text`
/// then lines starting with a space.
pub fn parse_kmsg(record: &str) -> Option<KmsgRecord> {
    let mut lines = record.split('\n');
    let first = lines.next()?;
    let (head, text) = first.split_once(';')?;
    let mut fields = head.split(',');
    let prefix: u32 = fields.next()?.trim().parse().ok()?;
    let seq = fields.next()?.parse().ok()?;
    let usec = fields.next()?.parse().ok()?;
    let flags = fields.next().unwrap_or("-");
    let props = lines
        .filter_map(|l| l.strip_prefix(' '))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), unescape(v)))
        .collect();
    Some(KmsgRecord {
        priority: (prefix & 7) as u8,
        facility: prefix >> 3,
        seq,
        usec,
        continuation: flags.contains('c'),
        text: unescape(text),
        props,
    })
}

/// A GPU fault or reset a log names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LogEvent {
    /// `NVRM: Xid (PCI:…): N, …`
    NvidiaXid { pci: Option<PciAddr>, xid: u32, pid: Option<u32>, process: Option<String> },
    /// amdgpu: a job on a ring didn't finish in time.
    AmdRingTimeout { pci: Option<PciAddr>, ring: String },
    AmdResetBegin { pci: Option<PciAddr> },
    AmdResetDone { pci: Option<PciAddr>, ok: bool },
    /// Newer kernels: "device wedged, but recovered through reset".
    AmdRecovered { pci: Option<PciAddr> },
    /// Another amdgpu fault line (description 4.2, E's kinds).
    AmdFault { pci: Option<PciAddr>, text: String },
    /// i915 `GPU HANG: ecode …, in <process> [<pid>]`.
    IntelHang { pci: Option<PciAddr>, process: Option<String>, pid: Option<u32> },
    /// i915 resetting the chip.
    IntelReset { pci: Option<PciAddr> },
    /// xe: the description only guesses the text (open question 4), so this is
    /// marked as a guess wherever it shows.
    XeReset { pci: Option<PciAddr>, text: String },
    /// A DRM device declared unusable (`WEDGED=<method>`; `none`: recovered).
    DrmWedged { card: String, method: String },
    /// Windows: Display 4101, the driver stopped answering and was recovered.
    Tdr { vendor: Option<Vendor>, driver: Option<String> },
    /// Windows: an event of a GPU driver's own provider.
    DriverEvent { vendor: Vendor, provider: String, id: u32 },
    /// Windows: WHEA-Logger (a hardware error).
    HardwareError { id: u32 },
    /// Windows: WHEA-Logger at the level of a warning or below: an error the PC
    /// corrected itself (event 17, often a PCI Express port's). No fault, and no
    /// crash record: these are only counted.
    CorrectedHardwareError { id: u32 },
    /// Windows: Kernel-Power 41, logged at the next boot (0: no blue screen).
    UnexpectedShutdown { bugcheck: Option<u64> },
    /// Windows: EventLog 6008, logged at the next boot.
    PreviousShutdownUnexpected,
    /// Windows: WER 1001 LiveKernelEvent (141: engine timeout, 117: adapter
    /// timeout).
    LiveKernelEvent { code: String },
    /// A GPU driver was installed (Windows: UserPnp 20003 naming a GPU
    /// driver). Not a fault: the driver starts the card again, which drops
    /// values a tuning program set (docs/protocols/gpu-tuning-safety-survey.md,
    /// candidate 5).
    DriverInstalled { vendor: Option<Vendor>, driver: Option<String> },
    /// Linux: a DRM card device was added (the driver loaded again, or the
    /// card came back). Not a fault.
    DeviceAdded { card: String },
}

impl LogEvent {
    pub fn vendor(&self) -> Option<Vendor> {
        match self {
            LogEvent::NvidiaXid { .. } => Some(Vendor::Nvidia),
            LogEvent::AmdRingTimeout { .. }
            | LogEvent::AmdResetBegin { .. }
            | LogEvent::AmdResetDone { .. }
            | LogEvent::AmdRecovered { .. }
            | LogEvent::AmdFault { .. } => Some(Vendor::Amd),
            LogEvent::IntelHang { .. } | LogEvent::IntelReset { .. } | LogEvent::XeReset { .. } => Some(Vendor::Intel),
            LogEvent::Tdr { vendor, .. } | LogEvent::DriverInstalled { vendor, .. } => *vendor,
            LogEvent::DriverEvent { vendor, .. } => Some(*vendor),
            _ => None,
        }
    }

    pub fn pci(&self) -> Option<PciAddr> {
        match self {
            LogEvent::NvidiaXid { pci, .. }
            | LogEvent::AmdRingTimeout { pci, .. }
            | LogEvent::AmdResetBegin { pci }
            | LogEvent::AmdResetDone { pci, .. }
            | LogEvent::AmdRecovered { pci }
            | LogEvent::AmdFault { pci, .. }
            | LogEvent::IntelHang { pci, .. }
            | LogEvent::IntelReset { pci }
            | LogEvent::XeReset { pci, .. } => *pci,
            _ => None,
        }
    }

    /// Whether it says the card faulted or was reset (as opposed to a marker
    /// such as "reset finished, recovered" that follows one).
    pub fn is_fault(&self) -> bool {
        match self {
            LogEvent::AmdResetDone { ok, .. } => !ok,
            LogEvent::AmdRecovered { .. } => false,
            LogEvent::DrmWedged { method, .. } => method != "none",
            LogEvent::NvidiaXid { xid, .. } => *xid != 154,
            LogEvent::DriverInstalled { .. } | LogEvent::DeviceAdded { .. } | LogEvent::CorrectedHardwareError { .. } => false,
            _ => true,
        }
    }

    /// Whose event it is for a test on the card with this vendor and PCI
    /// address (description 4.1, 5.3: a test fails on its own card's faults).
    ///
    /// - An event that names a PCI address is that card's, and no other's.
    /// - A vendor's driver event without an address (a Windows TDR naming the
    ///   driver, an event of the driver's own provider, a kernel line without
    ///   an address) is the card's when the vendor is its own. A TDR that
    ///   names no driver is taken as the card's: the load runs on it.
    /// - A Windows live kernel dump is the card's only when its code is one
    ///   of the display driver's timeouts ([`GPU_TIMEOUT_CODES`]); other
    ///   drivers write live dumps too.
    /// - A hardware error (WHEA) names no device here, and an unexpected
    ///   shutdown is about the boot before: neither is tied to a card. They
    ///   are kept with the step and shown, and don't fail it.
    pub fn concerns(&self, vendor: Option<Vendor>, pci: Option<PciAddr>) -> Concern {
        if let (Some(a), Some(b)) = (self.pci(), pci) {
            return if a.same(&b) { Concern::Card } else { Concern::AnotherCard };
        }
        match self {
            LogEvent::HardwareError { .. }
            | LogEvent::CorrectedHardwareError { .. }
            | LogEvent::UnexpectedShutdown { .. }
            | LogEvent::PreviousShutdownUnexpected
            | LogEvent::DriverInstalled { .. }
            | LogEvent::DeviceAdded { .. } => Concern::Untied,
            LogEvent::LiveKernelEvent { code } => {
                if GPU_TIMEOUT_CODES.iter().any(|c| code.eq_ignore_ascii_case(c)) {
                    Concern::Card
                } else {
                    Concern::Untied
                }
            }
            _ => match self.vendor() {
                Some(v) if Some(v) != vendor => Concern::AnotherCard,
                _ => Concern::Card,
            },
        }
    }

    /// Whether it is only known from a guess of its text.
    pub fn guessed(&self) -> bool {
        matches!(self, LogEvent::XeReset { .. })
    }

    /// In plain words.
    pub fn summary(&self) -> String {
        match self {
            LogEvent::NvidiaXid { xid, pci, .. } => {
                let at = pci.map(|p| format!(" on {:02x}:{:02x}", p.bus, p.device)).unwrap_or_default();
                format!("NVIDIA Xid {xid}{at}: {}", xid_meaning(*xid))
            }
            LogEvent::AmdRingTimeout { ring, .. } => format!("AMD: a job on ring {ring} timed out"),
            LogEvent::AmdResetBegin { .. } => "AMD: GPU reset started".into(),
            LogEvent::AmdResetDone { ok: true, .. } => "AMD: GPU reset finished, recovered".into(),
            LogEvent::AmdResetDone { ok: false, .. } => "AMD: GPU reset failed".into(),
            LogEvent::AmdRecovered { .. } => "AMD: the device was wedged and recovered through a reset".into(),
            LogEvent::AmdFault { .. } => "AMD: a GPU fault in the kernel log".into(),
            LogEvent::IntelHang { process, pid, .. } => match (process, pid) {
                (Some(p), Some(id)) => format!("Intel: GPU hang in {p} (process {id})"),
                (Some(p), None) => format!("Intel: GPU hang in {p}"),
                _ => "Intel: GPU hang".into(),
            },
            LogEvent::IntelReset { .. } => "Intel: the GPU was reset".into(),
            LogEvent::XeReset { .. } => "Intel (xe): probably a GPU reset (the log's words are a guess)".into(),
            LogEvent::DrmWedged { card, method } if method == "none" => format!("{card}: a reset happened and the device recovered"),
            LogEvent::DrmWedged { card, method } => format!("{card}: the device is unusable (recovery: {method})"),
            LogEvent::Tdr { vendor, driver } => {
                let who = vendor.map(Vendor::name).or(driver.as_deref()).unwrap_or("the display driver");
                format!("{who}: the display driver stopped answering and was recovered (TDR)")
            }
            LogEvent::DriverEvent { provider, id, .. } => format!("{provider}: driver event {id}"),
            LogEvent::HardwareError { id } => format!("Hardware error (WHEA event {id})"),
            LogEvent::CorrectedHardwareError { id } => format!("Corrected hardware error (WHEA event {id})"),
            LogEvent::UnexpectedShutdown { bugcheck: Some(0) } => {
                "The PC restarted unexpectedly without a blue screen (hard reset or power loss)".into()
            }
            LogEvent::UnexpectedShutdown { bugcheck: Some(code) } => format!("The PC crashed with a blue screen (bug check {code:#x})"),
            LogEvent::UnexpectedShutdown { bugcheck: None } => "The PC restarted unexpectedly".into(),
            LogEvent::PreviousShutdownUnexpected => "The previous shutdown was unexpected".into(),
            LogEvent::LiveKernelEvent { code } => format!("Windows recorded a GPU timeout (live kernel event {code})"),
            LogEvent::DriverInstalled { vendor, driver } => {
                let who = vendor.map(Vendor::name).or(driver.as_deref()).unwrap_or("a graphics");
                format!("{who} driver installed")
            }
            LogEvent::DeviceAdded { card } => format!("{card}: the graphics device was added (its driver loaded again)"),
        }
    }
}

/// The live kernel dump codes of a display driver's timeout (description 4.1):
/// 141 an engine timed out, 117 the adapter timed out, 142 the process that
/// caused engine timeouts was blocked from the GPU.
pub const GPU_TIMEOUT_CODES: [&str; 3] = ["141", "117", "142"];

/// Whose event it is, for a test on one card ([`LogEvent::concerns`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Concern {
    /// The tested card's or its driver's: a fault among these fails the step.
    Card,
    /// Another card's (its address or its vendor says so): not the test's.
    AnotherCard,
    /// Tied to no card: kept with the step as a note, never fails it.
    Untied,
}

/// NVIDIA's catalogue meaning of the Xid numbers that matter for an undervolt
/// (description 5.6), in short.
pub fn xid_meaning(xid: u32) -> &'static str {
    match xid {
        8 => "the GPU stopped processing",
        13 => "graphics engine exception",
        31 => "memory management fault",
        32 => "DMA controller fault",
        43 => "channel reset after a software fault",
        45 => "a program was torn down",
        48 => "uncorrectable memory error",
        62 => "internal micro-controller halt",
        69 => "graphics engine class error",
        79 => "the GPU has fallen off the bus",
        109 => "context switch timeout",
        119 | 120 => "GSP firmware error",
        154 => "recovery action",
        _ => "driver error",
    }
}

/// The PCI address right after `prefix` (up to the first of `:` space or `)`
/// that ends it).
fn pci_after(line: &str, prefix: &str) -> Option<PciAddr> {
    let rest = &line[line.find(prefix)? + prefix.len()..];
    let end = rest.find([' ', ')', ',']).unwrap_or(rest.len());
    PciAddr::parse(rest[..end].trim_end_matches(':'))
}

/// The number after `key=` up to a comma or space.
fn number_after(text: &str, key: &str) -> Option<u32> {
    let rest = &text[text.find(key)? + key.len()..];
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn word_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let rest = &text[text.find(key)? + key.len()..];
    let end = rest.find([',', ' ']).unwrap_or(rest.len());
    Some(rest[..end].trim()).filter(|w| !w.is_empty())
}

/// Whether `text` has `word` as a whole word ("hang", not "change").
fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric()) && !after.is_some_and(|c| c.is_ascii_alphanumeric())
    })
}

/// What a kernel log line says about a GPU, if anything.
pub fn classify_kernel_line(line: &str) -> Option<LogEvent> {
    if let Some(at) = line.find("NVRM: Xid (") {
        let rest = &line[at + "NVRM: Xid (".len()..];
        let close = rest.find(')')?;
        let pci = rest[..close].strip_prefix("PCI:").and_then(PciAddr::parse);
        let after = rest[close + 1..].trim_start_matches(':').trim_start();
        let end = after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len());
        let xid = after[..end].parse().ok()?;
        return Some(LogEvent::NvidiaXid {
            pci,
            xid,
            pid: number_after(after, "pid="),
            process: word_after(after, "name=").map(str::to_string),
        });
    }
    let lower = line.to_ascii_lowercase();
    if lower.contains("amdgpu") {
        let pci = pci_after(line, "amdgpu ");
        if let Some(i) = lower.find("ring ")
            && lower.contains("timeout")
        {
            let ring = line[i + 5..].split_whitespace().next().unwrap_or("?").to_string();
            return Some(LogEvent::AmdRingTimeout { pci, ring });
        }
        if lower.contains("gpu reset begin") {
            return Some(LogEvent::AmdResetBegin { pci });
        }
        if lower.contains("gpu reset(") || lower.contains("gpu reset succeeded") || lower.contains("gpu reset failed") {
            if lower.contains("succeeded") {
                return Some(LogEvent::AmdResetDone { pci, ok: true });
            }
            if lower.contains("failed") {
                return Some(LogEvent::AmdResetDone { pci, ok: false });
            }
        }
        if lower.contains("device wedged, but recovered through reset") {
            return Some(LogEvent::AmdRecovered { pci });
        }
        let fault = lower.contains("guilty")
            || lower.contains("page fault")
            || lower.contains("protection fault")
            || has_word(&lower, "hang")
            || lower.contains("gpu recover")
            || lower.contains("reset failed")
            || (has_word(&lower, "mes") && lower.contains("failed"))
            || (lower.contains("ring test") && lower.contains("failed"))
            || (lower.contains("idle") && lower.contains("failed to"))
            || lower.contains("device lost");
        return fault.then(|| LogEvent::AmdFault { pci, text: line.trim().to_string() });
    }
    if line.contains("i915 ") || line.starts_with("i915") {
        let pci = pci_after(line, "i915 ");
        if let Some(at) = line.find("GPU HANG:") {
            let rest = &line[at..];
            let (process, pid) = match rest.find(", in ") {
                Some(i) => {
                    let what = &rest[i + 5..];
                    let open = what.rfind('[');
                    let name = open.map_or(what, |o| &what[..o]).trim();
                    let pid = open.and_then(|o| what[o + 1..].trim_end_matches(|c: char| !c.is_ascii_digit()).parse().ok());
                    (Some(name.to_string()).filter(|n| !n.is_empty()), pid)
                }
                None => (None, None),
            };
            return Some(LogEvent::IntelHang { pci, process, pid });
        }
        if line.contains("Resetting chip") {
            return Some(LogEvent::IntelReset { pci });
        }
        return None;
    }
    if line.starts_with("xe ") || line.contains(" xe 0000:") {
        let pci = pci_after(line, "xe ");
        if line.contains("Timedout job") || (line.contains("GT") && lower.contains("reset")) {
            return Some(LogEvent::XeReset { pci, text: line.trim().to_string() });
        }
    }
    None
}

/// A DRM uevent's properties: `WEDGED=<method>` on a `drm` device; a card
/// device added (`ACTION=add`, `DEVNAME=dri/cardN`, not a connector or a
/// render node).
pub fn classify_uevent(props: &[(String, String)]) -> Option<LogEvent> {
    let get = |k: &str| props.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    if get("SUBSYSTEM") != Some("drm") {
        return None;
    }
    if get("ACTION") == Some("add") {
        let name = get("DEVNAME")?.rsplit('/').next()?;
        let card = name.strip_prefix("card").filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))?;
        return Some(LogEvent::DeviceAdded { card: format!("card{card}") });
    }
    let method = get("WEDGED")?;
    let card = get("DEVNAME").map(|d| d.rsplit('/').next().unwrap_or(d)).unwrap_or("a DRM device");
    Some(LogEvent::DrmWedged { card: card.to_string(), method: method.to_string() })
}

/// A kernel record as a GPU event: the text, or the uevent properties it carries.
pub fn classify_kmsg(r: &KmsgRecord) -> Option<LogEvent> {
    classify_kernel_line(&r.text).or_else(|| classify_uevent(&r.props))
}

/// Whether `e` is only Candela tearing down its own worker (NVIDIA Xid 45 for a
/// process Candela just ended, description 5.6), which says nothing about the
/// card.
pub fn is_own_teardown(e: &LogEvent, own_pids: &[u32]) -> bool {
    matches!(e, LogEvent::NvidiaXid { xid: 45, pid: Some(pid), .. } if own_pids.contains(pid))
}

/// The parts of a Windows event that matter, from its XML rendering.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WinEvent {
    pub provider: String,
    pub id: u32,
    pub record_id: u64,
    /// As Windows writes it: `2026-12-17T10:11:12.1234567Z`.
    pub time: String,
    pub channel: String,
    /// Its level: 1 critical, 2 error, 3 warning, 4 information (0: always logged).
    pub level: Option<u8>,
    /// The event's data fields, in order.
    pub data: Vec<String>,
}

/// The value of attribute `attr` of the first `<tag …>` in `xml`.
fn xml_attr(xml: &str, tag: &str, attr: &str) -> Option<String> {
    let start = xml.find(&format!("<{tag}"))?;
    let end = start + xml[start..].find('>')?;
    let head = &xml[start..end];
    let key = format!("{attr}=");
    let at = head.find(&key)? + key.len();
    let quote = head[at..].chars().next()?;
    let rest = &head[at + 1..];
    Some(xml_unescape(&rest[..rest.find(quote)?]))
}

/// The text inside the first `<tag …>…</tag>`.
fn xml_text(xml: &str, tag: &str) -> Option<String> {
    let open = xml.find(&format!("<{tag}"))?;
    let body = open + xml[open..].find('>')? + 1;
    if xml[..body].ends_with("/>") {
        return Some(String::new());
    }
    let close = body + xml[body..].find(&format!("</{tag}>"))?;
    Some(xml_unescape(&xml[body..close]))
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Reads an event from its XML rendering (`EvtRender` with the event XML flag).
pub fn parse_win_event(xml: &str) -> Option<WinEvent> {
    let system = &xml[xml.find("<System")?..];
    let mut data = Vec::new();
    if let Some(ed) = xml.find("<EventData").or_else(|| xml.find("<UserData")) {
        let mut rest = &xml[ed..];
        while let Some(i) = rest.find("<Data") {
            rest = &rest[i..];
            let tag_end = rest.find('>').unwrap_or(rest.len());
            if rest[..tag_end].ends_with('/') {
                data.push(String::new());
                rest = &rest[tag_end..];
                continue;
            }
            let body = tag_end + 1;
            let Some(close) = rest[body..].find("</Data>") else { break };
            data.push(xml_unescape(&rest[body..body + close]));
            rest = &rest[body + close..];
        }
    }
    Some(WinEvent {
        provider: xml_attr(system, "Provider", "Name")?,
        id: xml_text(system, "EventID")?.trim().parse().ok()?,
        record_id: xml_text(system, "EventRecordID").and_then(|r| r.trim().parse().ok()).unwrap_or(0),
        time: xml_attr(system, "TimeCreated", "SystemTime").unwrap_or_default(),
        channel: xml_text(system, "Channel").unwrap_or_default(),
        level: xml_text(system, "Level").and_then(|l| l.trim().parse().ok()),
        data,
    })
}

/// The GPU driver providers of each vendor (description 2, 7.5). Intel's names
/// beyond the provider ones are a guess (open question 3).
pub const DRIVER_PROVIDERS: [(&str, Vendor); 8] = [
    ("nvlddmkm", Vendor::Nvidia),
    ("amdkmdag", Vendor::Amd),
    ("amdkmdap", Vendor::Amd),
    ("amdwddmg", Vendor::Amd),
    ("igdkmd64", Vendor::Intel),
    ("igdkmdn64", Vendor::Intel),
    ("igfx", Vendor::Intel),
    ("igfxn", Vendor::Intel),
];

/// The vendor whose driver a text names.
fn vendor_named(text: &str) -> Option<(Vendor, &'static str)> {
    let lower = text.to_ascii_lowercase();
    // Longer names first, so `igfxn` isn't taken for `igfx`.
    let mut names = DRIVER_PROVIDERS;
    names.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    names.into_iter().find(|(n, _)| lower.contains(n)).map(|(n, v)| (v, n))
}

/// What a Windows event says about a GPU, if anything.
pub fn classify_win_event(e: &WinEvent) -> Option<LogEvent> {
    let provider = e.provider.as_str();
    let lower = provider.to_ascii_lowercase();
    if lower == "display" && e.id == 4101 {
        let named = vendor_named(&e.data.join(" "));
        return Some(LogEvent::Tdr { vendor: named.map(|n| n.0), driver: named.map(|n| n.1.to_string()) });
    }
    if let Some((_, vendor)) = DRIVER_PROVIDERS.iter().find(|(n, _)| lower == *n) {
        return Some(LogEvent::DriverEvent { vendor: *vendor, provider: provider.to_string(), id: e.id });
    }
    // The description names the provider `WHEA-Logger`; Windows may write it with
    // its full name (open question in the description).
    // A warning (or information) is an error the hardware corrected; without a level,
    // or at an error's, it stays a hardware error.
    if lower == "whea-logger" || lower == "microsoft-windows-whea-logger" {
        if matches!(e.level, Some(3 | 4)) {
            return Some(LogEvent::CorrectedHardwareError { id: e.id });
        }
        return Some(LogEvent::HardwareError { id: e.id });
    }
    if lower == "microsoft-windows-kernel-power" && e.id == 41 {
        let bugcheck = e.data.first().and_then(|d| {
            let d = d.trim();
            d.strip_prefix("0x").map_or_else(|| d.parse().ok(), |h| u64::from_str_radix(h, 16).ok())
        });
        return Some(LogEvent::UnexpectedShutdown { bugcheck });
    }
    if lower == "eventlog" && e.id == 6008 {
        return Some(LogEvent::PreviousShutdownUnexpected);
    }
    // A driver installed (survey candidate 5: "UserPnp 20003"). What its data
    // holds isn't described: only one that names a GPU driver counts (open
    // question 20 in docs/protocols/gpu-undervolt-interfaces.md).
    if (lower == "microsoft-windows-userpnp" || lower == "userpnp") && e.id == 20003 {
        let named = vendor_named(&e.data.join(" "))?;
        return Some(LogEvent::DriverInstalled { vendor: Some(named.0), driver: Some(named.1.to_string()) });
    }
    if lower == "windows error reporting" && e.id == 1001 && e.data.iter().any(|d| d.contains("LiveKernelEvent")) {
        // The code's field isn't described: the first short hex number after the
        // event name (141, 117, 1b8).
        let code = e
            .data
            .iter()
            .skip_while(|d| !d.contains("LiveKernelEvent"))
            .map(|d| d.trim())
            .find(|d| (2..=4).contains(&d.len()) && d.chars().all(|c| c.is_ascii_hexdigit()))
            .unwrap_or_default();
        return Some(LogEvent::LiveKernelEvent { code: code.to_string() });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The description's 13.2 lines, as the description gives them.
    #[test]
    fn nvidia_xid_records() {
        let r = parse_kmsg("3,4711,9876543210,-;NVRM: Xid (PCI:0000:01:00): 79, pid=1234, name=game, GPU has fallen off the bus.").unwrap();
        assert_eq!((r.priority, r.facility, r.seq, r.continuation), (3, 0, 4711, false));
        assert!((r.seconds() - 9876.543210).abs() < 1e-9);
        let e = classify_kmsg(&r).unwrap();
        assert_eq!(
            e,
            LogEvent::NvidiaXid {
                pci: Some(PciAddr { domain: 0, bus: 1, device: 0, function: None }),
                xid: 79,
                pid: Some(1234),
                process: Some("game".into())
            }
        );
        assert_eq!(e.vendor(), Some(Vendor::Nvidia));
        assert!(e.is_fault());
        assert_eq!(e.summary(), "NVIDIA Xid 79 on 01:00: the GPU has fallen off the bus");
        // Older drivers add the function.
        let old = classify_kernel_line("NVRM: Xid (PCI:0000:0b:00.1): 13, Graphics Exception").unwrap();
        assert_eq!(old.pci(), Some(PciAddr { domain: 0, bus: 0x0b, device: 0, function: Some(1) }));
    }

    #[test]
    fn candelas_own_worker_teardown_is_ignored() {
        let r = parse_kmsg("3,4712,9876600000,-;NVRM: Xid (PCI:0000:01:00): 45, pid=5678, name=candela-gpu-worker, Ch 00000010").unwrap();
        let e = classify_kmsg(&r).unwrap();
        assert!(is_own_teardown(&e, &[5678]));
        assert!(!is_own_teardown(&e, &[42]));
        // Someone else's 45 isn't ours.
        let other = classify_kernel_line("NVRM: Xid (PCI:0000:01:00): 45, pid=99, name=game, Ch 1").unwrap();
        assert!(!is_own_teardown(&other, &[5678]));
    }

    #[test]
    fn amd_lines() {
        let pci = Some(PciAddr { domain: 0, bus: 3, device: 0, function: Some(0) });
        assert_eq!(
            classify_kernel_line("amdgpu 0000:03:00.0: amdgpu: ring gfx_0.0.0 timeout, signaled seq=20481, emitted seq=20483"),
            Some(LogEvent::AmdRingTimeout { pci, ring: "gfx_0.0.0".into() })
        );
        assert_eq!(classify_kernel_line("amdgpu 0000:03:00.0: amdgpu: GPU reset begin!"), Some(LogEvent::AmdResetBegin { pci }));
        let done = classify_kernel_line("amdgpu 0000:03:00.0: amdgpu: GPU reset(1) succeeded!").unwrap();
        assert_eq!(done, LogEvent::AmdResetDone { pci, ok: true });
        assert!(!done.is_fault());
        assert_eq!(classify_kernel_line("amdgpu 0000:03:00.0: amdgpu: GPU reset(2) failed"), Some(LogEvent::AmdResetDone { pci, ok: false }));
        assert_eq!(
            classify_kernel_line("amdgpu 0000:03:00.0: amdgpu: device wedged, but recovered through reset"),
            Some(LogEvent::AmdRecovered { pci })
        );
        assert!(matches!(
            classify_kernel_line("amdgpu 0000:03:00.0: amdgpu: [gfxhub] page fault (src_id:0 ring:24 vmid:3)"),
            Some(LogEvent::AmdFault { .. })
        ));
        // Ordinary start-up lines are nothing.
        assert_eq!(classify_kernel_line("amdgpu 0000:03:00.0: amdgpu: ring gfx_0.0.0 uses VM inv eng 0 on hub 0"), None);
        assert_eq!(classify_kernel_line("amdgpu 0000:03:00.0: amdgpu: SMU is initialized successfully!"), None);
        assert_eq!(classify_kernel_line("amdgpu 0000:03:00.0: amdgpu: power state change, 3 messages"), None);
        assert!(matches!(classify_kernel_line("amdgpu 0000:03:00.0: amdgpu: MES failed to respond"), Some(LogEvent::AmdFault { .. })));
    }

    #[test]
    fn intel_lines() {
        let pci = Some(PciAddr { domain: 0, bus: 0, device: 2, function: Some(0) });
        assert_eq!(
            classify_kernel_line("i915 0000:00:02.0: [drm] GPU HANG: ecode 12:1:85dffffb, in game [4242]"),
            Some(LogEvent::IntelHang { pci, process: Some("game".into()), pid: Some(4242) })
        );
        assert_eq!(classify_kernel_line("i915 0000:00:02.0: [drm] Resetting chip for stopped heartbeat on rcs0"), Some(LogEvent::IntelReset { pci }));
        assert_eq!(classify_kernel_line("i915 0000:00:02.0: [drm] Finished loading DMC firmware"), None);
        let xe = classify_kernel_line("xe 0000:03:00.0: [drm] GT0: reset started").unwrap();
        assert!(xe.guessed());
    }

    #[test]
    fn drm_wedged_uevent() {
        let props: Vec<(String, String)> = [("SUBSYSTEM", "drm"), ("DEVNAME", "dri/card1"), ("WEDGED", "none")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let e = classify_uevent(&props).unwrap();
        assert_eq!(e, LogEvent::DrmWedged { card: "card1".into(), method: "none".into() });
        assert!(!e.is_fault(), "recovered: telemetry only");
        assert!(classify_uevent(&props[..2]).is_none());
        // In a kmsg record's continuation lines.
        let r = parse_kmsg("6,100,5,-;some text\n SUBSYSTEM=drm\n DEVNAME=dri/card0\n WEDGED=rebind\n").unwrap();
        assert!(classify_kmsg(&r).is_some_and(|e| e.is_fault()));
    }

    #[test]
    fn a_drm_card_added_and_a_gpu_driver_installed() {
        let props = |list: &[(&str, &str)]| -> Vec<(String, String)> { list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() };
        let added = props(&[("ACTION", "add"), ("SUBSYSTEM", "drm"), ("DEVNAME", "dri/card1")]);
        let e = classify_uevent(&added).unwrap();
        assert_eq!(e, LogEvent::DeviceAdded { card: "card1".into() });
        assert!(!e.is_fault());
        // Render nodes, connectors and other subsystems aren't a card coming back.
        assert!(classify_uevent(&props(&[("ACTION", "add"), ("SUBSYSTEM", "drm"), ("DEVNAME", "dri/renderD128")])).is_none());
        assert!(classify_uevent(&props(&[("ACTION", "add"), ("SUBSYSTEM", "drm")])).is_none());
        assert!(classify_uevent(&props(&[("ACTION", "change"), ("SUBSYSTEM", "drm"), ("DEVNAME", "dri/card1")])).is_none());
        assert!(classify_uevent(&props(&[("ACTION", "add"), ("SUBSYSTEM", "usb"), ("DEVNAME", "dri/card1")])).is_none());
        // Windows: only an install that names a GPU driver.
        let nv = parse_win_event(&win("Microsoft-Windows-UserPnp", 20003, &["oem42.inf", "nvlddmkm"])).unwrap();
        let e = classify_win_event(&nv).unwrap();
        assert_eq!(e, LogEvent::DriverInstalled { vendor: Some(Vendor::Nvidia), driver: Some("nvlddmkm".into()) });
        assert!(!e.is_fault());
        assert_eq!(e.summary(), "NVIDIA driver installed");
        let usb = parse_win_event(&win("Microsoft-Windows-UserPnp", 20003, &["usbstor"])).unwrap();
        assert_eq!(classify_win_event(&usb), None);
    }

    #[test]
    fn kmsg_escapes_and_continuations() {

        let r = parse_kmsg("12,7,1000,c,more;caf\\xc3\\xa9 \\x5c\n SUBSYSTEM=pci\n DEVICE=+pci:0000:01:00.0").unwrap();
        assert_eq!((r.priority, r.facility, r.continuation), (4, 1, true));
        assert_eq!(r.text, "café \\");
        assert_eq!(r.props[1], ("DEVICE".into(), "+pci:0000:01:00.0".into()));
        assert!(parse_kmsg("garbage").is_none());
    }

    fn win(provider: &str, id: u32, data: &[&str]) -> String {
        let data: String = data.iter().map(|d| format!("<Data>{d}</Data>")).collect();
        format!(
            "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='{provider}'/><EventID Qualifiers='0'>{id}</EventID><Level>3</Level><TimeCreated SystemTime='2026-12-17T10:11:12.5000000Z'/><EventRecordID>4242</EventRecordID><Channel>System</Channel></System><EventData>{data}</EventData></Event>"
        )
    }

    #[test]
    fn windows_tdr_events() {
        let e = parse_win_event(&win("Display", 4101, &["nvlddmkm", ""])).unwrap();
        assert_eq!((e.id, e.record_id, e.channel.as_str()), (4101, 4242, "System"));
        assert_eq!(e.time, "2026-12-17T10:11:12.5000000Z");
        assert_eq!(classify_win_event(&e), Some(LogEvent::Tdr { vendor: Some(Vendor::Nvidia), driver: Some("nvlddmkm".into()) }));
        let amd = parse_win_event(&win("Display", 4101, &["amdkmdag", ""])).unwrap();
        assert_eq!(classify_win_event(&amd).and_then(|e| e.vendor()), Some(Vendor::Amd));
        let nv = parse_win_event(&win("nvlddmkm", 153, &["\\Device\\Video3", "Error occurred on GPUID: 100"])).unwrap();
        assert_eq!(classify_win_event(&nv), Some(LogEvent::DriverEvent { vendor: Vendor::Nvidia, provider: "nvlddmkm".into(), id: 153 }));
        assert_eq!(classify_win_event(&parse_win_event(&win("Service Control Manager", 7036, &[])).unwrap()), None);
    }

    #[test]
    fn a_corrected_hardware_error_is_no_fault() {
        let at = |level: &str| win("Microsoft-Windows-WHEA-Logger", 17, &[]).replace("<Level>3</Level>", level);
        let corrected = classify_win_event(&parse_win_event(&at("<Level>3</Level>")).unwrap()).unwrap();
        assert_eq!(corrected, LogEvent::CorrectedHardwareError { id: 17 });
        assert!(!corrected.is_fault());
        assert_eq!(corrected.concerns(Some(Vendor::Nvidia), None), Concern::Untied);
        // An error, or no level: a hardware error as before.
        for level in ["<Level>2</Level>", "<Level>1</Level>", ""] {
            let e = classify_win_event(&parse_win_event(&at(level)).unwrap()).unwrap();
            assert_eq!(e, LogEvent::HardwareError { id: 17 }, "{level}");
            assert!(e.is_fault());
        }
    }

    #[test]
    fn only_the_tested_cards_events_are_its_own() {
        let here = PciAddr::parse("0000:01:00.0");
        let nv = Some(Vendor::Nvidia);
        let xid = |at: &str| LogEvent::NvidiaXid { pci: PciAddr::parse(at), xid: 79, pid: None, process: None };
        assert_eq!(xid("0000:01:00").concerns(nv, here), Concern::Card);
        assert_eq!(xid("0000:21:00").concerns(nv, here), Concern::AnotherCard, "the second card's Xid");
        // Windows names no address: the vendor's driver decides.
        let tdr = |v| LogEvent::Tdr { vendor: v, driver: None };
        assert_eq!(tdr(nv).concerns(nv, None), Concern::Card);
        assert_eq!(tdr(Some(Vendor::Intel)).concerns(nv, None), Concern::AnotherCard, "the integrated GPU's reset");
        assert_eq!(tdr(None).concerns(nv, None), Concern::Card);
        let own = LogEvent::DriverEvent { vendor: Vendor::Nvidia, provider: "nvlddmkm".into(), id: 153 };
        assert_eq!(own.concerns(nv, here), Concern::Card);
        assert_eq!(own.concerns(Some(Vendor::Amd), None), Concern::AnotherCard);
        // A corrected hardware error of some device, another driver's live
        // dump, the last boot's shutdown: tied to no card.
        assert_eq!(LogEvent::HardwareError { id: 17 }.concerns(nv, here), Concern::Untied);
        assert_eq!(LogEvent::LiveKernelEvent { code: "1a8".into() }.concerns(nv, here), Concern::Untied);
        assert_eq!(LogEvent::LiveKernelEvent { code: String::new() }.concerns(nv, here), Concern::Untied);
        assert_eq!(LogEvent::UnexpectedShutdown { bugcheck: Some(0) }.concerns(nv, here), Concern::Untied);
        assert_eq!(LogEvent::PreviousShutdownUnexpected.concerns(nv, here), Concern::Untied);
        // The display driver's own timeouts are the card's.
        assert_eq!(LogEvent::LiveKernelEvent { code: "141".into() }.concerns(nv, here), Concern::Card);
        assert_eq!(LogEvent::LiveKernelEvent { code: "117".into() }.concerns(nv, here), Concern::Card);
        // A wedged DRM device names no address or vendor here.
        assert_eq!(LogEvent::DrmWedged { card: "card1".into(), method: "rebind".into() }.concerns(nv, here), Concern::Card);
    }

    #[test]
    fn kernel_power_41_without_a_blue_screen() {
        let xml = "<Event><System><Provider Name=\"Microsoft-Windows-Kernel-Power\" Guid=\"{x}\"/><EventID>41</EventID><TimeCreated SystemTime=\"2026-12-17T10:20:00.0Z\"/><EventRecordID>9</EventRecordID></System><EventData><Data Name=\"BugcheckCode\">0</Data><Data Name=\"BugcheckParameter1\">0x0</Data></EventData></Event>";
        let e = classify_win_event(&parse_win_event(xml).unwrap()).unwrap();
        assert_eq!(e, LogEvent::UnexpectedShutdown { bugcheck: Some(0) });
        assert_eq!(e.summary(), "The PC restarted unexpectedly without a blue screen (hard reset or power loss)");
        let blue = xml.replace(">0</Data><Data Name=\"BugcheckParameter1\"", ">278</Data><Data Name=\"BugcheckParameter1\"");
        assert_eq!(classify_win_event(&parse_win_event(&blue).unwrap()), Some(LogEvent::UnexpectedShutdown { bugcheck: Some(278) }));
    }

    #[test]
    fn pci_addresses_compare_as_numbers() {
        let nvml = PciAddr::parse("00000000:00:1C.0").unwrap();
        let sysfs = PciAddr::parse("0000:00:1c.0").unwrap();
        assert_eq!(nvml, sysfs);
        assert!(PciAddr::parse("0000:00:1c").unwrap().same(&sysfs));
        assert!(!PciAddr::parse("0000:00:1b.0").unwrap().same(&sysfs));
        assert_eq!(sysfs.to_string(), "0000:00:1c.0");
        assert_eq!(PciAddr::parse("01:00.0").unwrap().bus, 1);
        assert!(PciAddr::parse("nonsense").is_none());
    }
}
