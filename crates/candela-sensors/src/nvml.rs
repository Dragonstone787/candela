//! NVIDIA GPUs through NVML, loaded at runtime (`libnvidia-ml.so.1` / `nvml.dll`).
//! Without an NVIDIA driver the source is simply not created.
//!
//! On Windows `nvml.dll` is loaded by its full path in the system folder, where
//! the driver puts it (the folder as `GetSystemDirectoryW` names it). Loaded by
//! its bare name, a `nvml.dll` in a folder on the user's `PATH` would be found
//! first, and run with Candela's rights, administrator rights included.
//!
//! The NVML calls are collected into a [`GpuSample`]; turning a sample into
//! readings ([`map_gpu`]) is a pure function so it can be tested without a GPU.
//!
//! The fans are read on every poll only while something uses their readings
//! ([`candela_gpu::fans::want_readings`]), else every 5 s: one fan reading costs the
//! driver about 0.7 ms of a processor (it spins), every other reading a few µs. In
//! between the last values are given again, as [`Kept`] readings with the time of
//! their read.
//!
//! Ids: `nvml/pci-<bus>-<device>-<function>/temp`, the card's PCI location written
//! like the GPU counters' and ADL's key. NVML's own numbering of the cards may
//! change between reboots; the location stays while the card stays in its slot.
//! Earlier versions used that number (`nvml/gpu0/temp`): see [`card_keys`].

use crate::poller::{BlockingSource, Reopened};
use crate::util::{asleep, reading};
use candela_core::{Kept, SensorKind, SensorReading};
use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use nvml_wrapper::error::NvmlError;
use nvml_wrapper::{Device, Nvml};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How often the GPU list is refreshed (and unsupported queries retried).
const RESCAN_EVERY: Duration = Duration::from_secs(30);

/// NVML is loaded afresh after failing for this long: a driver update while
/// Candela runs ends the NVML it had.
const REOPEN_AFTER: Duration = Duration::from_secs(10);

/// The PCI Express error counters are read this often: they hardly ever change, and
/// reading them takes the driver longer than everything else together (4.7 ms of a
/// processor for the 14 of an RTX 3090, 0.02 ms for its temperature; see
/// docs/research/service-performance.md).
const PCIE_EVERY: Duration = Duration::from_secs(5);

/// Whether a signal or sensor id is an NVIDIA card's fan reading: `gpu.fan` (made of
/// them), `sensor:nvml/<card>/fan1`, `nvml/<card>/fan1_rpm`, ...
pub fn is_gpu_fan(name: &str) -> bool {
    if name == "gpu.fan" {
        return true;
    }
    let id = name.strip_prefix("sensor:").unwrap_or(name);
    nvml_card_of(id).is_some_and(|(_, reading)| is_fan_reading(reading))
}

/// `fan1`, `fan1_rpm`, ...: a fan's reading of a card ([`map_gpu`]).
fn is_fan_reading(reading: &str) -> bool {
    reading.strip_prefix("fan").is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()))
}

/// One GPU's values; `None` where the GPU or driver does not report them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GpuSample {
    pub temp_c: Option<u32>,
    /// The memory (`NVML_FI_DEV_MEMORY_TEMP`): mostly data-centre cards with HBM
    /// report it; GeForce cards don't.
    pub mem_temp_c: Option<u32>,
    pub gpu_util: Option<u32>,
    pub mem_util: Option<u32>,
    pub power_mw: Option<u32>,
    pub power_limit_mw: Option<u32>,
    pub clock_graphics_mhz: Option<u32>,
    pub clock_memory_mhz: Option<u32>,
    pub clock_sm_mhz: Option<u32>,
    pub clock_video_mhz: Option<u32>,
    /// NVML's module (GPU and memory) and memory power scopes, W.
    pub power_module_w: Option<f64>,
    pub power_memory_w: Option<f64>,
    /// The PCI Express error counters the driver gives
    /// (`candela_gpu::nvml_fields::PCIE_FIELDS`).
    pub pcie: Vec<candela_gpu::nvml_fields::PcieCount>,
    /// Fan speed in percent of the maximum, per fan.
    pub fan_percent: Vec<Option<u32>>,
    /// Fan speed in RPM, per fan (newer drivers).
    pub fan_rpm: Vec<Option<u32>>,
    pub mem_used_bytes: Option<u64>,
    pub mem_total_bytes: Option<u64>,
    /// Video encoder and decoder load in percent.
    pub encoder_util: Option<u32>,
    pub decoder_util: Option<u32>,
    /// From NVAPI on Windows (`candela_smbus::nvapi_monitor`): the hot spot, the
    /// memory junction temperature of GeForce cards (NVML's memory temperature is for
    /// HBM cards) and the core voltage. The hot spot of RTX 50 cards comes from
    /// PawnIO's module (`candela_smbus::nvidia_temps`).
    pub hotspot_c: Option<f64>,
    pub vram_junction_c: Option<f64>,
    pub core_mv: Option<f64>,
    /// Each memory sensor by its place, °C: from PawnIO's module too.
    pub vram_sensors: Vec<(u8, f64)>,
}

/// The key of a card in its ids (`nvml/<key>/temp`): its PCI location (`pci-1-0-0`,
/// with the PCI domain first where it isn't 0), else its UUID, at last NVML's number
/// for it (`gpu0`).
pub(crate) fn card_key(bus_id: Option<&str>, uuid: Option<&str>, index: u32) -> String {
    if let Some((domain, bus, device, function)) = bus_id.and_then(pci_location) {
        return if domain == 0 {
            format!("pci-{bus}-{device}-{function}")
        } else {
            format!("pci-{domain}-{bus}-{device}-{function}")
        };
    }
    match uuid.map(str::trim).filter(|u| !u.is_empty()) {
        Some(u) => u.to_ascii_lowercase(),
        None => format!("gpu{index}"),
    }
}

/// NVML's bus id `"00000000:01:00.0"` (domain:bus:device.function, in hex) as numbers.
fn pci_location(bus_id: &str) -> Option<(u32, u32, u32, u32)> {
    let mut parts = bus_id.trim().trim_end_matches('\0').split(':');
    let (domain, bus, rest) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let (device, function) = rest.split_once('.')?;
    let hex = |s: &str| u32::from_str_radix(s, 16).ok();
    Some((hex(domain)?, hex(bus)?, hex(device)?, hex(function)?))
}

/// Linux: the file that says whether the card sleeps (reading it doesn't wake it,
/// asking NVML may).
fn power_file(bus_id: &str) -> Option<PathBuf> {
    let (domain, bus, device, function) = pci_location(bus_id)?;
    Some(PathBuf::from(format!(
        "/sys/bus/pci/devices/{domain:04x}:{bus:02x}:{device:02x}.{function:x}/power/runtime_status"
    )))
}

/// The order cards are counted in: by PCI location as numbers (bus 9 before bus
/// 10), as NVML counts them; then by NVML's number; then by UUID.
fn card_order(key: &str) -> (u8, [u32; 4], &str) {
    if let Some(rest) = key.strip_prefix("pci-") {
        let n: Option<Vec<u32>> = rest.split('-').map(|x| x.parse().ok()).collect();
        match n.as_deref() {
            Some(&[b, d, f]) => return (0, [0, b, d, f], key),
            Some(&[dom, b, d, f]) => return (0, [dom, b, d, f], key),
            _ => {}
        }
    }
    match key.strip_prefix("gpu").and_then(|n| n.parse().ok()) {
        Some(n) => (1, [n, 0, 0, 0], key),
        None => (2, [0; 4], key),
    }
}

/// The card key and the reading of an NVML id: `("pci-1-0-0", "temp")` for
/// `nvml/pci-1-0-0/temp`.
pub fn nvml_card_of(id: &str) -> Option<(&str, &str)> {
    id.strip_prefix("nvml/")?.split_once('/')
}

/// The NVIDIA card the GPU signals (`gpu.temp`, ...) come from, of the cards these
/// ids name: the one with the lowest PCI location, which NVML counts first.
pub fn first_nvml_card<'a>(ids: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    ids.into_iter()
        .filter_map(|id| nvml_card_of(id).map(|(key, _)| key))
        .min_by_key(|key| card_order(key))
}

/// The keys of this machine's NVIDIA cards in NVML's order, the card NVML numbers
/// 0 first: what `nvml/gpu<n>/...` ids of earlier versions meant. Loads NVML for
/// the moment; `None` without it.
pub fn card_keys() -> Option<Vec<String>> {
    let nvml = load().ok()?;
    let count = nvml.device_count().ok()?;
    Some(
        (0..count)
            .map(|index| match nvml.device_by_index(index) {
                Ok(dev) => key_of(&dev, index),
                Err(_) => format!("gpu{index}"),
            })
            .collect(),
    )
}

fn key_of(dev: &Device<'_>, index: u32) -> String {
    let bus_id = dev.pci_info().ok().map(|p| p.bus_id);
    let uuid = if bus_id.as_deref().and_then(pci_location).is_some() {
        None
    } else {
        dev.uuid().ok()
    };
    card_key(bus_id.as_deref(), uuid.as_deref(), index)
}

/// Turns one GPU's sample into readings with ids `nvml/<key>/...`.
pub(crate) fn map_gpu(key: &str, name: &str, s: &GpuSample) -> Vec<SensorReading> {
    use SensorKind as K;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let prefix = format!("nvml/{key}");
    let mut out = Vec::with_capacity(16);
    let mut push = |id: &str, kind: K, label: &str, value: f64, unit: &str| {
        out.push(reading(
            format!("{prefix}/{id}"),
            name,
            kind,
            label,
            value,
            unit,
        ));
    };
    if let Some(t) = s.temp_c {
        push("temp", K::Temperature, "GPU core", f64::from(t), "°C");
    }
    if let Some(t) = s.mem_temp_c {
        push("vram_temp", K::Temperature, "GPU memory", f64::from(t), "°C");
    } else if let Some(t) = s.vram_junction_c {
        push("vram_temp", K::Temperature, "GPU memory junction", t, "°C");
    } else if let Some(t) = s.vram_sensors.iter().map(|(_, c)| *c).reduce(f64::max) {
        push("vram_temp", K::Temperature, "GPU memory", t, "°C");
    }
    if let Some(t) = s.hotspot_c {
        push("hotspot", K::Temperature, "GPU hot spot", t, "°C");
    }
    if let Some(mv) = s.core_mv {
        push("voltage", K::Voltage, "GPU core", mv / 1000.0, "V");
    }
    if let Some(u) = s.encoder_util {
        push("encoder_load", K::Load, "Video encoder", f64::from(u), "%");
    }
    if let Some(u) = s.decoder_util {
        push("decoder_load", K::Load, "Video decoder", f64::from(u), "%");
    }
    if let Some(u) = s.gpu_util {
        push("load", K::Load, "GPU core", f64::from(u), "%");
    }
    if let Some(u) = s.mem_util {
        push(
            "mem_ctrl_load",
            K::Load,
            "Memory controller",
            f64::from(u),
            "%",
        );
    }
    if let (Some(used), Some(total)) = (s.mem_used_bytes, s.mem_total_bytes)
        && total > 0
    {
        push(
            "vram_load",
            K::Load,
            "VRAM",
            used as f64 * 100.0 / total as f64,
            "%",
        );
    }
    if let Some(used) = s.mem_used_bytes {
        push("vram_used", K::Data, "VRAM used", used as f64 / GIB, "GB");
    }
    if let Some(p) = s.power_mw {
        push("power", K::Power, "Board power", f64::from(p) / 1000.0, "W");
    }
    if let Some(p) = s.power_limit_mw {
        push(
            "power_limit",
            K::Power,
            "Power limit",
            f64::from(p) / 1000.0,
            "W",
        );
    }
    if let Some(c) = s.clock_graphics_mhz {
        push("clock_graphics", K::Clock, "Core", f64::from(c), "MHz");
    }
    if let Some(c) = s.clock_memory_mhz {
        push("clock_memory", K::Clock, "Memory", f64::from(c), "MHz");
    }
    if let Some(c) = s.clock_sm_mhz {
        push("clock_sm", K::Clock, "SM", f64::from(c), "MHz");
    }
    if let Some(c) = s.clock_video_mhz {
        push("clock_video", K::Clock, "Video", f64::from(c), "MHz");
    }
    if let Some(w) = s.power_module_w {
        push("power_module", K::Power, "Module power", w, "W");
    }
    if let Some(w) = s.power_memory_w {
        push("power_memory", K::Power, "Memory power", w, "W");
    }
    for c in &s.pcie {
        let label = candela_gpu::nvml_fields::PCIE_FIELDS.iter().find(|f| f.id == c.id).map_or(c.id, |f| f.label);
        push(&format!("pcie_{}", c.id), K::Other, label, c.count as f64, "");
    }
    for (i, pct) in s.fan_percent.iter().enumerate() {
        if let Some(pct) = pct {
            let n = i + 1;
            push(
                &format!("fan{n}"),
                K::Load,
                &format!("Fan {n} speed"),
                f64::from(*pct),
                "%",
            );
        }
    }
    for (i, rpm) in s.fan_rpm.iter().enumerate() {
        if let Some(rpm) = rpm {
            let n = i + 1;
            push(
                &format!("fan{n}_rpm"),
                K::Fan,
                &format!("Fan {n}"),
                f64::from(*rpm),
                "RPM",
            );
        }
    }
    for (id, c) in &s.vram_sensors {
        push(&format!("vram_sensor{id}"), K::Temperature, &format!("Memory sensor {id}"), *c, "°C");
    }
    out
}

/// Queries NVML reports as unsupported are not repeated every second.
#[derive(Clone, Copy, Default)]
struct Unsupported(u32);

impl Unsupported {
    const TEMP: u32 = 1 << 0;
    const UTIL: u32 = 1 << 1;
    const POWER: u32 = 1 << 2;
    const LIMIT: u32 = 1 << 3;
    const CLOCK_GR: u32 = 1 << 4;
    const CLOCK_MEM: u32 = 1 << 5;
    const MEMORY: u32 = 1 << 6;
    const FAN: u32 = 1 << 7;
    const FAN_RPM: u32 = 1 << 8;
    const MEM_TEMP: u32 = 1 << 9;
    const ENCODER: u32 = 1 << 10;
    const DECODER: u32 = 1 << 11;
    const CLOCK_SM: u32 = 1 << 12;
    const CLOCK_VIDEO: u32 = 1 << 13;
    const FIELDS: u32 = 1 << 14;

    fn has(self, bit: u32) -> bool {
        self.0 & bit != 0
    }
}

struct Gpu {
    index: u32,
    /// The key in its ids ([`card_key`]).
    key: String,
    name: String,
    fans: u32,
    unsupported: Unsupported,
    /// PCI bus and device, to find the card in NVAPI (Windows).
    #[cfg_attr(not(windows), allow(dead_code))]
    pci: Option<(u8, u8)>,
    /// The card in PawnIO's NVIDIA module, where that has something for it (Windows).
    #[cfg(windows)]
    module: Option<std::sync::Arc<candela_smbus::nvidia_temps::ThisCard>>,
    power: Option<PathBuf>,
    /// The PCI Express error counters as last read, and when (see [`PCIE_EVERY`]).
    pcie: Option<(Instant, Vec<candela_gpu::nvml_fields::PcieCount>)>,
    /// The fans as last read (see [`fans`]).
    fans_read: Option<FansRead>,
}

/// A card's fans as read: percent and RPM per fan, and when.
#[derive(Clone, Debug, PartialEq)]
struct FansRead {
    at: Instant,
    percent: Vec<Option<u32>>,
    rpm: Vec<Option<u32>>,
}

/// What reads a card's fans: NVML's device, or a pretend card in the tests.
trait FanCard {
    fn fan_percent(&self, fan: u32) -> Result<u32, NvmlError>;
    fn fan_rpm(&self, fan: u32) -> Result<u32, NvmlError>;
}

impl FanCard for Device<'_> {
    fn fan_percent(&self, fan: u32) -> Result<u32, NvmlError> {
        self.fan_speed(fan)
    }

    fn fan_rpm(&self, fan: u32) -> Result<u32, NvmlError> {
        self.fan_speed_rpm(fan)
    }
}

/// The card's fans: read anew when [`candela_gpu::fans::reading_due`] says (when
/// `wanted`, else every 5 s), else as last read. Returns them and whether they were
/// read anew.
fn fans<'g>(
    card: &impl FanCard,
    fans: u32,
    unsupported: &mut Unsupported,
    last: &'g mut Option<FansRead>,
    wanted: bool,
    now: Instant,
) -> Result<(&'g FansRead, bool), NvmlError> {
    let due = candela_gpu::fans::reading_due(last.as_ref().map(|r| r.at), wanted, now);
    if due {
        let mut read = FansRead {
            at: now,
            percent: Vec::with_capacity(fans as usize),
            rpm: Vec::with_capacity(fans as usize),
        };
        for fan in 0..fans {
            read.percent
                .push(query(unsupported, Unsupported::FAN, || card.fan_percent(fan))?);
            read.rpm
                .push(query(unsupported, Unsupported::FAN_RPM, || card.fan_rpm(fan))?);
        }
        *last = Some(read);
    }
    Ok((last.as_ref().expect("read above when there was none"), due))
}

impl Gpu {
    fn asleep(&self) -> bool {
        self.power.as_deref().is_some_and(asleep)
    }
}

/// The NVML source: keeps the library loaded and queries every GPU once per poll.
pub(crate) struct NvmlSource {
    nvml: Nvml,
    gpus: Vec<Gpu>,
    last_scan: Instant,
    /// NVAPI's read calls for what NVML lacks (Windows).
    #[cfg(windows)]
    nvapi: Option<candela_smbus::nvapi_monitor::win::Monitor>,
    /// The fan readings of the last poll that were given again, not read anew.
    kept: Kept,
}

impl NvmlSource {
    /// The source, opened again when the driver was replaced or wasn't ready yet.
    /// `None` when there is no NVIDIA driver.
    pub(crate) fn source() -> Option<Reopened<Self>> {
        let first = match load() {
            Ok(n) => Self::with(n),
            Err(NvmlError::LibloadingError(_)) | Err(NvmlError::LibraryNotFound) => {
                tracing::debug!("NVML not available (no NVIDIA driver)");
                return None;
            }
            Err(e) => Err(format!("NVML not available: {e}")),
        };
        if let Err(why) = &first {
            tracing::info!("{why}");
        }
        Some(Reopened::new("NVML", REOPEN_AFTER, first, || {
            load()
                .map_err(|e| format!("NVML not available: {e}"))
                .and_then(Self::with)
        }))
    }

    fn with(nvml: Nvml) -> Result<Self, String> {
        let mut source = Self {
            nvml,
            gpus: Vec::new(),
            last_scan: Instant::now(),
            #[cfg(windows)]
            nvapi: None,
            kept: Vec::new(),
        };
        source.scan();
        if source.gpus.is_empty() {
            return Err(NO_GPU.into());
        }
        Ok(source)
    }

    fn scan(&mut self) {
        self.last_scan = Instant::now();
        #[cfg(windows)]
        if self.nvapi.is_none() {
            self.nvapi = candela_smbus::nvapi_monitor::win::Monitor::open()
                .inspect_err(|e| tracing::debug!("NVAPI not used for sensors: {e}"))
                .ok();
        }
        let count = self.nvml.device_count().unwrap_or(0);
        let mut gpus = Vec::with_capacity(count as usize);
        for index in 0..count {
            let Ok(dev) = self.nvml.device_by_index(index) else {
                continue;
            };
            let name = dev.name().unwrap_or_else(|_| format!("NVIDIA GPU {index}"));
            let name = if name.starts_with("NVIDIA") {
                name
            } else {
                format!("NVIDIA {name}")
            };
            let info = dev.pci_info().ok();
            let pci = info.as_ref().map(|p| (p.bus as u8, p.device as u8));
            #[cfg(windows)]
            let module = info.as_ref().and_then(|p| pci_location(&p.bus_id)).and_then(|(_, bus, device, function)| {
                use candela_smbus::nvidia_temps::{Location, card};
                card(Location { bus: bus as u8, device: device as u8, function: function as u8 }, &name)
            });
            gpus.push(Gpu {
                index,
                key: key_of(&dev, index),
                name,
                fans: dev.num_fans().unwrap_or(0).min(8),
                unsupported: Unsupported::default(),
                pci,
                #[cfg(windows)]
                module,
                power: info.and_then(|p| power_file(&p.bus_id)),
                pcie: None,
                fans_read: None,
            });
        }
        self.gpus = gpus;
    }
}

/// The source's error while NVML names no card.
const NO_GPU: &str = "NVML loaded but it reports no GPU";

/// Loads and starts NVML: on Windows `nvml.dll` from the system folder only,
/// elsewhere the driver's library as the system's loader finds it.
fn load() -> Result<Nvml, NvmlError> {
    #[cfg(windows)]
    {
        let path = crate::win::system_dir()
            .map(|dir| dir.join("nvml.dll"))
            .ok_or(NvmlError::LibraryNotFound)?;
        Nvml::builder().lib_path(path.as_os_str()).init()
    }
    #[cfg(not(windows))]
    {
        Nvml::init()
    }
}

/// Runs one NVML query unless it was unsupported before; remembers `NotSupported`.
fn query<T>(
    unsupported: &mut Unsupported,
    bit: u32,
    f: impl FnOnce() -> Result<T, NvmlError>,
) -> Result<Option<T>, NvmlError> {
    if unsupported.has(bit) {
        return Ok(None);
    }
    match f() {
        Ok(v) => Ok(Some(v)),
        Err(
            NvmlError::NotSupported
            | NvmlError::FunctionNotFound
            | NvmlError::FailedToLoadSymbol(_),
        ) => {
            unsupported.0 |= bit;
            Ok(None)
        }
        Err(e @ NvmlError::GpuLost) => Err(e),
        Err(_) => Ok(None),
    }
}

/// The memory temperature through `nvmlDeviceGetFieldValues`
/// (`NVML_FI_DEV_MEMORY_TEMP`, documented in `nvml.h`). A card without the sensor
/// answers `NotSupported` for the field, which marks it unsupported for good.
fn memory_temp(dev: &Device<'_>) -> Result<Option<u32>, NvmlError> {
    use nvml_wrapper::enums::device::SampleValue;
    use nvml_wrapper::structs::device::FieldId;
    use nvml_wrapper::sys_exports::field_id::NVML_FI_DEV_MEMORY_TEMP;
    let mut all = dev.field_values_for(&[FieldId(NVML_FI_DEV_MEMORY_TEMP)])?;
    let sample = all.pop().ok_or(NvmlError::NotSupported)??;
    Ok(match sample.value? {
        SampleValue::U32(t) => Some(t),
        SampleValue::U64(t) => u32::try_from(t).ok(),
        SampleValue::I64(t) => u32::try_from(t).ok(),
        SampleValue::F64(t) if t.is_finite() && t >= 0.0 => Some(t as u32),
        SampleValue::F64(_) => None,
    }
    .filter(|t| (1..150).contains(t)))
}

/// What the source asks NVAPI for: the thermal sensors where the card's generation
/// gives a value through them (not RTX 50) and the core voltage. Never the base and
/// boost clocks: no reading is made of them (the Performance page reads its own).
/// The voltage is asked every time, as nothing simple tells whether anything uses
/// it now.
#[cfg_attr(not(windows), allow(dead_code))]
fn nvapi_ask(name: &str) -> candela_smbus::nvapi_monitor::Ask {
    use candela_smbus::nvapi_monitor::{Ask, generation};
    Ask { thermal: Ask::thermal_for(generation(name)), clocks: false, voltage: true }
}

/// One card's sample, and when its fans were read if that was not now (see [`fans`]).
fn sample(
    nvml: &Nvml,
    dev: &Device<'_>,
    gpu: &mut Gpu,
    fans_wanted: bool,
) -> Result<(GpuSample, Option<Instant>), NvmlError> {
    let u = &mut gpu.unsupported;
    let mut s = GpuSample {
        temp_c: query(u, Unsupported::TEMP, || {
            dev.temperature(TemperatureSensor::Gpu)
        })?,
        ..GpuSample::default()
    };
    if let Some(util) = query(u, Unsupported::UTIL, || dev.utilization_rates())? {
        s.gpu_util = Some(util.gpu);
        s.mem_util = Some(util.memory);
    }
    s.mem_temp_c = query(u, Unsupported::MEM_TEMP, || memory_temp(dev))?.flatten();
    s.power_mw = query(u, Unsupported::POWER, || dev.power_usage())?;
    s.power_limit_mw = query(u, Unsupported::LIMIT, || dev.enforced_power_limit())?;
    s.clock_graphics_mhz = query(u, Unsupported::CLOCK_GR, || dev.clock_info(Clock::Graphics))?;
    s.clock_memory_mhz = query(u, Unsupported::CLOCK_MEM, || dev.clock_info(Clock::Memory))?;
    s.clock_sm_mhz = query(u, Unsupported::CLOCK_SM, || dev.clock_info(Clock::SM))?;
    s.clock_video_mhz = query(u, Unsupported::CLOCK_VIDEO, || dev.clock_info(Clock::Video))?;
    let counters_due = gpu.pcie.as_ref().is_none_or(|(at, _)| at.elapsed() >= PCIE_EVERY);
    let read = if counters_due { candela_gpu::nvml_fields::read } else { candela_gpu::nvml_fields::read_powers };
    if let Some(f) = query(u, Unsupported::FIELDS, || read(nvml, dev))? {
        s.power_module_w = f.power_module_w;
        s.power_memory_w = f.power_memory_w;
        if counters_due {
            gpu.pcie = Some((Instant::now(), f.pcie));
        }
        s.pcie = gpu.pcie.as_ref().map(|(_, counts)| counts.clone()).unwrap_or_default();
    }
    if let Some(mem) = query(u, Unsupported::MEMORY, || dev.memory_info())? {
        s.mem_used_bytes = Some(mem.used);
        s.mem_total_bytes = Some(mem.total);
    }
    let (read, anew) = fans(dev, gpu.fans, u, &mut gpu.fans_read, fans_wanted, Instant::now())?;
    s.fan_percent.clone_from(&read.percent);
    s.fan_rpm.clone_from(&read.rpm);
    let kept_since = (!anew).then_some(read.at);
    let u = &mut gpu.unsupported;
    s.encoder_util = query(u, Unsupported::ENCODER, || dev.encoder_utilization())?
        .map(|e| e.utilization);
    s.decoder_util = query(u, Unsupported::DECODER, || dev.decoder_utilization())?
        .map(|d| d.utilization);
    Ok((s, kept_since))
}

impl BlockingSource for NvmlSource {
    fn name(&self) -> &str {
        "NVML"
    }

    fn kept(&self) -> Kept {
        self.kept.clone()
    }

    fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        self.kept.clear();
        let fans_wanted = candela_gpu::fans::readings_wanted();
        // Not while a card sleeps: asking for its name may wake it.
        if self.last_scan.elapsed() >= RESCAN_EVERY && !self.gpus.iter().any(Gpu::asleep) {
            self.scan();
        }
        if self.gpus.is_empty() {
            anyhow::bail!(NO_GPU);
        }
        let mut out = Vec::new();
        let mut lost = None;
        for gpu in &mut self.gpus {
            if gpu.asleep() {
                continue;
            }
            let dev = match self.nvml.device_by_index(gpu.index) {
                Ok(d) => d,
                Err(e) => {
                    lost = Some(format!("GPU {}: {e}", gpu.index));
                    continue;
                }
            };
            match sample(&self.nvml, &dev, gpu, fans_wanted) {
                #[allow(unused_mut)]
                Ok((mut s, kept_since)) => {
                    #[cfg(windows)]
                    if let (Some(m), Some((bus, device))) = (self.nvapi.as_mut(), gpu.pci)
                        && let Some(n) = m.read(bus, device, &gpu.name, nvapi_ask(&gpu.name))
                    {
                        s.hotspot_c = n.hotspot_c;
                        s.vram_junction_c = n.vram_c;
                        s.core_mv = n.core_mv;
                    }
                    // A dead handle (a driver update): opened again at the next look.
                    #[cfg(windows)]
                    if self.nvapi.as_ref().is_some_and(|m| m.is_lost()) {
                        tracing::info!("NVAPI: the card's handle is no longer valid; opened again");
                        self.nvapi = None;
                    }
                    #[cfg(windows)]
                    if let Some(m) = &gpu.module {
                        let temps = m.read().temps;
                        s.hotspot_c = s.hotspot_c.or(temps.hotspot_c);
                        s.vram_sensors = temps.memory.iter().map(|t| (t.id, t.c)).collect();
                    }
                    let readings = map_gpu(&gpu.key, &gpu.name, &s);
                    if let Some(at) = kept_since {
                        self.kept.extend(readings.iter().filter(|r| is_gpu_fan(&r.id)).map(|r| (r.id.clone(), at)));
                    }
                    out.extend(readings);
                }
                Err(e) => lost = Some(format!("{} (GPU {}): {e}", gpu.name, gpu.index)),
            }
        }
        if let Some(e) = lost {
            // Look for the GPUs again on the next poll.
            // (The clock may have started less than that long ago: then the scan
            // comes when it is due anyway.)
            if let Some(due) = Instant::now().checked_sub(RESCAN_EVERY) {
                self.last_scan = due;
            }
            if out.is_empty() {
                anyhow::bail!("{e}");
            }
            tracing::warn!("NVML: {e}");
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(r: &'a [SensorReading], id: &str) -> &'a SensorReading {
        r.iter()
            .find(|x| x.id == id)
            .unwrap_or_else(|| panic!("no {id}"))
    }

    #[test]
    fn nvapi_is_asked_only_for_what_gives_a_reading() {
        let rtx50 = nvapi_ask("NVIDIA GeForce RTX 5090");
        assert_eq!((rtx50.thermal, rtx50.clocks, rtx50.voltage), (false, false, true));
        let rtx30 = nvapi_ask("NVIDIA GeForce RTX 3090");
        assert_eq!((rtx30.thermal, rtx30.clocks, rtx30.voltage), (true, false, true));
    }

    #[test]
    fn maps_a_full_sample() {
        let s = GpuSample {
            temp_c: Some(64),
            mem_temp_c: Some(71),
            gpu_util: Some(97),
            mem_util: Some(41),
            power_mw: Some(523_450),
            power_limit_mw: Some(575_000),
            clock_graphics_mhz: Some(2805),
            clock_memory_mhz: Some(14001),
            clock_sm_mhz: Some(2805),
            clock_video_mhz: Some(1455),
            power_module_w: None,
            power_memory_w: Some(41.5),
            pcie: vec![
                candela_gpu::nvml_fields::PcieCount { id: "replay", count: 0 },
                candela_gpu::nvml_fields::PcieCount { id: "recovery", count: 9 },
            ],
            fan_percent: vec![Some(55), Some(56)],
            fan_rpm: vec![Some(1650), None],
            mem_used_bytes: Some(12 * 1024 * 1024 * 1024),
            mem_total_bytes: Some(32 * 1024 * 1024 * 1024),
            encoder_util: Some(12),
            decoder_util: Some(0),
            hotspot_c: None,
            vram_junction_c: Some(80.0),
            core_mv: Some(1015.0),
            vram_sensors: vec![(0, 74.0)],
        };
        let r = map_gpu("gpu0", "NVIDIA GeForce RTX 5090", &s);
        assert!(r.iter().all(|x| x.hardware == "NVIDIA GeForce RTX 5090"));
        let t = find(&r, "nvml/gpu0/temp");
        assert_eq!(
            (t.value, t.kind, t.unit.as_str()),
            (64.0, SensorKind::Temperature, "°C")
        );
        assert_eq!(find(&r, "nvml/gpu0/load").value, 97.0);
        // NVML's memory temperature (HBM cards) wins over NVAPI's junction.
        assert_eq!(find(&r, "nvml/gpu0/vram_temp").value, 71.0);
        assert_eq!(find(&r, "nvml/gpu0/encoder_load").value, 12.0);
        assert_eq!(find(&r, "nvml/gpu0/decoder_load").value, 0.0);
        let v = find(&r, "nvml/gpu0/voltage");
        assert_eq!((v.value, v.kind, v.unit.as_str()), (1.015, SensorKind::Voltage, "V"));
        assert!(!r.iter().any(|x| x.id == "nvml/gpu0/hotspot"), "none on RTX 50");
        assert_eq!(find(&r, "nvml/gpu0/mem_ctrl_load").value, 41.0);
        assert!((find(&r, "nvml/gpu0/power").value - 523.45).abs() < 1e-9);
        assert_eq!(find(&r, "nvml/gpu0/power_limit").value, 575.0);
        assert_eq!(find(&r, "nvml/gpu0/clock_graphics").value, 2805.0);
        assert_eq!(find(&r, "nvml/gpu0/clock_memory").value, 14001.0);
        assert_eq!(find(&r, "nvml/gpu0/vram_load").value, 37.5);
        assert_eq!(find(&r, "nvml/gpu0/vram_used").value, 12.0);
        assert_eq!(find(&r, "nvml/gpu0/fan2").value, 56.0);
        let rpm = find(&r, "nvml/gpu0/fan1_rpm");
        assert_eq!(
            (rpm.value, rpm.kind, rpm.label.as_str()),
            (1650.0, SensorKind::Fan, "Fan 1")
        );
        assert!(!r.iter().any(|x| x.id == "nvml/gpu0/fan2_rpm"));
        assert_eq!(find(&r, "nvml/gpu0/clock_sm").value, 2805.0);
        assert_eq!(find(&r, "nvml/gpu0/clock_video").label, "Video");
        assert_eq!(find(&r, "nvml/gpu0/power_memory").value, 41.5);
        assert!(!r.iter().any(|x| x.id == "nvml/gpu0/power_module"), "not on GeForce");
        let rec = find(&r, "nvml/gpu0/pcie_recovery");
        assert_eq!((rec.value, rec.kind, rec.label.as_str()), (9.0, SensorKind::Other, "PCIe link recoveries"));
        assert_eq!(find(&r, "nvml/gpu0/pcie_replay").value, 0.0);
        assert!(!r.iter().any(|x| x.id == "nvml/gpu0/pcie_fatal"), "not given: hidden");
    }

    /// A GeForce card on Windows: the memory junction and hot spot come from NVAPI.
    #[test]
    fn maps_nvapi_values() {
        let s = GpuSample {
            hotspot_c: Some(61.5),
            vram_junction_c: Some(70.0),
            ..GpuSample::default()
        };
        let r = map_gpu("pci-1-0-0", "NVIDIA GeForce RTX 3090", &s);
        let t = find(&r, "nvml/pci-1-0-0/vram_temp");
        assert_eq!((t.value, t.label.as_str()), (70.0, "GPU memory junction"));
        assert_eq!(find(&r, "nvml/pci-1-0-0/hotspot").value, 61.5);
    }

    /// An RTX 50 card on Windows: the hot spot and memory come from PawnIO's module,
    /// under the ids they have on every card, so that alerts, curves and screens find
    /// them; each memory sensor is a reading of its own.
    #[test]
    fn maps_the_modules_temperatures() {
        let s = GpuSample {
            temp_c: Some(60),
            hotspot_c: Some(71.5),
            vram_sensors: vec![(0, 60.0), (3, 62.0), (40, 58.0)],
            ..GpuSample::default()
        };
        let r = map_gpu("pci-1-0-0", "NVIDIA GeForce RTX 5090", &s);
        let t = find(&r, "nvml/pci-1-0-0/vram_temp");
        assert_eq!((t.value, t.label.as_str()), (62.0, "GPU memory"));
        let one = find(&r, "nvml/pci-1-0-0/vram_sensor3");
        assert_eq!((one.value, one.label.as_str(), one.kind), (62.0, "Memory sensor 3", SensorKind::Temperature));
        let signals = crate::aliases(&r);
        let signal = |name: &str| signals.iter().find(|(n, _)| n == name).map(|(_, v)| *v);
        assert_eq!((signal("gpu.hotspot"), signal("gpu.vram_temp"), signal("gpu.temp")), (Some(71.5), Some(62.0), Some(60.0)));
        // An RTX 3090: NVAPI's memory junction stays the card's memory temperature.
        let s = GpuSample { vram_junction_c: Some(80.0), ..s };
        let r = map_gpu("pci-1-0-0", "NVIDIA GeForce RTX 3090", &s);
        assert_eq!(find(&r, "nvml/pci-1-0-0/vram_temp").value, 80.0);
        assert_eq!(find(&r, "nvml/pci-1-0-0/vram_sensor40").value, 58.0);
    }

    #[test]
    fn maps_a_sparse_sample() {
        let s = GpuSample {
            temp_c: Some(40),
            mem_used_bytes: Some(1),
            mem_total_bytes: Some(0),
            ..GpuSample::default()
        };
        let r = map_gpu("pci-1-0-0", "NVIDIA RTX A2000", &s);
        let ids: Vec<&str> = r.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["nvml/pci-1-0-0/temp", "nvml/pci-1-0-0/vram_used"]);
    }

    #[test]
    fn the_power_file_is_the_cards_own() {
        assert_eq!(
            power_file("00000000:0A:1B.0").unwrap().to_str().unwrap(),
            "/sys/bus/pci/devices/0000:0a:1b.0/power/runtime_status"
        );
        assert_eq!(power_file("nonsense"), None);
    }

    #[test]
    fn cards_are_keyed_by_their_pci_location() {
        assert_eq!(card_key(Some("00000000:01:00.0"), None, 0), "pci-1-0-0");
        // Lowercase, four-digit domains and the device in hex, as NVML writes them.
        assert_eq!(card_key(Some("0000:0a:1b.0"), Some("GPU-x"), 1), "pci-10-27-0");
        assert_eq!(card_key(Some("00000001:41:00.0"), None, 0), "pci-1-65-0-0");
        // Without a location: the UUID, at last NVML's number.
        let uuid = "GPU-A1B2C3D4-0102-0304-0506-0708090a0b0c";
        assert_eq!(card_key(Some("?"), Some(uuid), 0), "gpu-a1b2c3d4-0102-0304-0506-0708090a0b0c");
        assert_eq!(card_key(None, None, 2), "gpu2");
    }

    #[test]
    fn the_first_card_is_the_lowest_pci_location() {
        let first = |ids: &[&'static str]| first_nvml_card(ids.iter().copied());
        // Bus 9 comes before bus 10, as NVML counts (not as text sorts).
        let ids = ["nvml/pci-10-0-0/temp", "nvml/pci-9-0-0/temp", "nvml/pci-10-0-0/load"];
        assert_eq!(first(&ids), Some("pci-9-0-0"));
        assert_eq!(first(&["nvml/gpu-afc4/temp", "nvml/gpu1/temp", "nvml/pci-65-0-0/temp"]), Some("pci-65-0-0"));
        assert_eq!(first(&["nvml/gpu10/temp", "nvml/gpu2/temp"]), Some("gpu2"));
        assert_eq!(first(&["d3dkmt/pci-3-0-0/temp", "hwmon/x/temp1"]), None);
        assert_eq!(nvml_card_of("nvml/pci-1-0-0/fan1_rpm"), Some(("pci-1-0-0", "fan1_rpm")));
        assert_eq!(nvml_card_of("adl/pci-1-0-0/hotspot"), None);
    }

    /// Reads the NVIDIA GPUs of the machine running the tests, if there are any.
    #[test]
    fn reads_this_machine() {
        let Some(Ok(mut src)) = load().ok().map(NvmlSource::with) else {
            return;
        };
        let r = src.poll().expect("poll");
        assert!(r.iter().all(|x| x.value.is_finite()));
        // The first card NVML counts is the one the GPU signals come from.
        let keys = card_keys().expect("NVML loads a second time");
        let first = first_nvml_card(r.iter().map(|x| x.id.as_str())).expect("NVML ids");
        assert_eq!(first, keys[0]);
        assert!(first.starts_with("pci-"), "{first}");
        assert!(r.iter().any(|x| x.id == format!("nvml/{first}/temp")));
        // The PCI Express counters aren't read again yet (`PCIE_EVERY`), but stay.
        let read_at = |src: &NvmlSource| src.gpus.iter().map(|g| g.pcie.as_ref().map(|(at, _)| *at)).collect::<Vec<_>>();
        let ids = |r: &[SensorReading]| r.iter().map(|x| x.id.clone()).filter(|id| id.contains("/pcie_")).collect::<Vec<_>>();
        let before = read_at(&src);
        let again = src.poll().expect("poll");
        assert_eq!(ids(&again), ids(&r));
        assert_eq!(read_at(&src), before);
    }

    /// A card with two fans that counts the fan calls.
    #[derive(Default)]
    struct Pretend {
        calls: std::cell::Cell<u32>,
        rpm: std::cell::Cell<u32>,
    }

    impl FanCard for Pretend {
        fn fan_percent(&self, fan: u32) -> Result<u32, NvmlError> {
            self.calls.set(self.calls.get() + 1);
            Ok(30 + fan)
        }

        fn fan_rpm(&self, fan: u32) -> Result<u32, NvmlError> {
            self.calls.set(self.calls.get() + 1);
            Ok(self.rpm.get() + fan)
        }
    }

    /// `polls` polls a second apart from `start`, `wanted` at each; the calls they
    /// made and how many read anew.
    fn run(card: &Pretend, last: &mut Option<FansRead>, start: Instant, polls: std::ops::Range<u64>, wanted: impl Fn(u64) -> bool) -> (u32, Vec<u64>) {
        let mut u = Unsupported::default();
        let before = card.calls.get();
        let mut anew = Vec::new();
        for n in polls {
            let now = start + Duration::from_secs(n);
            let (read, fresh) = fans(card, 2, &mut u, last, wanted(n), now).expect("read");
            assert_eq!(read.percent, [Some(30), Some(31)]);
            if fresh {
                assert_eq!(read.at, now);
                anew.push(n);
            } else {
                assert!(read.at < now, "a kept value is as old as its read");
            }
        }
        (card.calls.get() - before, anew)
    }

    #[test]
    fn fans_at_rest_are_read_every_five_seconds() {
        let card = Pretend::default();
        let mut last = None;
        let (calls, anew) = run(&card, &mut last, Instant::now(), 0..30, |_| false);
        // 2 fans x (percent, RPM) at 0, 5, 10, 15, 20, 25 s: 24 calls instead of 120.
        assert_eq!(anew, [0, 5, 10, 15, 20, 25]);
        assert_eq!(calls, 24);
    }

    #[test]
    fn fans_in_use_are_read_on_every_poll() {
        let card = Pretend::default();
        let mut last = None;
        let (calls, anew) = run(&card, &mut last, Instant::now(), 0..30, |_| true);
        assert_eq!(anew, (0..30).collect::<Vec<_>>());
        assert_eq!(calls, 120);
    }

    #[test]
    fn fans_follow_when_a_user_comes_and_goes() {
        let card = Pretend::default();
        let mut last = None;
        let start = Instant::now();
        // At rest until 7 s, used from 7 to 12 s, at rest again.
        let (_, anew) = run(&card, &mut last, start, 0..25, |n| (7..12).contains(&n));
        // A user's first poll reads at once; after it the next read is 5 s after the last.
        assert_eq!(anew, [0, 5, 7, 8, 9, 10, 11, 16, 21]);
        // A changed value shows at the next read, not before.
        card.rpm.set(1500);
        let (read, fresh) = fans(&card, 2, &mut Unsupported::default(), &mut last, false, start + Duration::from_secs(25)).expect("read");
        assert!(!fresh && read.rpm == [Some(0), Some(1)]);
        let (read, fresh) = fans(&card, 2, &mut Unsupported::default(), &mut last, false, start + Duration::from_secs(26)).expect("read");
        assert!(fresh && read.rpm == [Some(1500), Some(1501)]);
    }

    #[test]
    fn fan_names_are_told() {
        for yes in ["gpu.fan", "sensor:nvml/pci-1-0-0/fan1", "nvml/pci-1-0-0/fan2_rpm", "sensor:nvml/gpu0/fan1_rpm"] {
            assert!(is_gpu_fan(yes), "{yes}");
        }
        for no in ["gpu.temp", "gpu.fans", "sensor:nvml/pci-1-0-0/temp", "sensor:adl/pci-3-0-0/fan", "fan:hub/fan1", "nvml/pci-1-0-0/fanout"] {
            assert!(!is_gpu_fan(no), "{no}");
        }
    }
}
