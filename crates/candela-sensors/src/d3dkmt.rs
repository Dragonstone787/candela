//! AMD, Intel and other graphics cards (NVML covers NVIDIA's) through Windows'
//! own GPU counters, the ones Task Manager shows: `D3DKMTQueryAdapterInfo` with
//! `KMTQAITYPE_ADAPTERPERFDATA` (drivers of WDDM 2.4 and newer) gives the
//! temperature, the fan speed, the power draw in percent of the card's limit and
//! the memory clock; `KMTQAITYPE_NODEPERFDATA` gives the 3D engine's clock. It
//! needs no rights and no vendor software, and only reads.
//!
//! The structures follow Microsoft's `d3dkmthk.h` and `d3dkmddi.h` (checked
//! against the `Windows.Wdk.Graphics.Direct3D` metadata that windows-sys is made
//! from; the tests check their sizes). Turning the values into readings
//! ([`map_adapter`]) is pure and tested on any system.
//!
//! Ids: `d3dkmt/pci-<bus>-<device>-<function>/temp`; the PCI location stays the
//! same while the card stays in its slot.

use crate::util::reading;
use candela_core::{SensorKind, SensorReading};

/// What Windows reports for one adapter; zero where the driver reports nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Sample {
    /// Tenths of a degree Celsius.
    pub temperature_dc: u32,
    pub fan_rpm: u32,
    /// The driver reports a fan (it states the fan's maximum speed). A fan at 0
    /// RPM is then a fan standing still, as many do at idle.
    pub has_fan: bool,
    /// Tenths of a percent of the card's power limit.
    pub power_permille: u32,
    pub memory_hz: u64,
    /// The 3D engine.
    pub core_hz: u64,
}

/// One adapter's readings, with ids `d3dkmt/<key>/...`. `vram_bytes` (the
/// dedicated video memory) lets the aliases prefer a discrete card over an
/// integrated one.
pub(crate) fn map_adapter(
    key: &str,
    name: &str,
    vram_bytes: u64,
    s: &Sample,
) -> Vec<SensorReading> {
    use SensorKind as K;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let prefix = format!("d3dkmt/{key}");
    let mut out = Vec::with_capacity(6);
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
    if s.temperature_dc > 0 {
        push(
            "temp",
            K::Temperature,
            "GPU",
            f64::from(s.temperature_dc) / 10.0,
            "°C",
        );
    }
    if s.core_hz > 0 {
        push(
            "clock_graphics",
            K::Clock,
            "Core",
            s.core_hz as f64 / 1e6,
            "MHz",
        );
    }
    if s.memory_hz > 0 {
        push(
            "clock_memory",
            K::Clock,
            "Memory",
            s.memory_hz as f64 / 1e6,
            "MHz",
        );
    }
    if s.power_permille > 0 {
        push(
            "power_load",
            K::Load,
            "Power (of its limit)",
            f64::from(s.power_permille) / 10.0,
            "%",
        );
    }
    if s.has_fan {
        push("fan_rpm", K::Fan, "Fan", f64::from(s.fan_rpm), "RPM");
    }
    if vram_bytes > 0 {
        push("vram_total", K::Data, "VRAM", vram_bytes as f64 / GIB, "GB");
    }
    out
}

/// PCI vendors whose adapters are left out: NVIDIA (NVML reads them, with more)
/// and Microsoft (the Basic Render Driver, a software adapter).
const SKIPPED_VENDORS: [u32; 2] = [0x10de, 0x1414];

/// A stable key for an adapter: its PCI location, else its PCI ids and its place
/// among adapters with the same ids.
fn adapter_key(location: Option<(u32, u32, u32)>, vendor: u32, device: u32, nth: usize) -> String {
    match location {
        Some((bus, dev, func)) => format!("pci-{bus}-{dev}-{func}"),
        None => format!("{vendor:04x}-{device:04x}-{nth}"),
    }
}

/// The FFI declarations, laid out like `d3dkmthk.h`; built everywhere so the
/// tests can check the sizes, used on Windows only. Every field is there for its
/// place in the structure, read or not.
#[allow(dead_code)]
mod sys {
    pub type NtStatus = i32;
    /// `D3DKMT_HANDLE`.
    pub type Handle = u32;

    pub const KMTQAITYPE_GETSEGMENTSIZE: i32 = 3;
    pub const KMTQAITYPE_ADAPTERADDRESS: i32 = 6;
    pub const KMTQAITYPE_ADAPTERREGISTRYINFO: i32 = 8;
    pub const KMTQAITYPE_ADAPTERTYPE: i32 = 15;
    pub const KMTQAITYPE_NODEMETADATA: i32 = 25;
    pub const KMTQAITYPE_PHYSICALADAPTERDEVICEIDS: i32 = 31;
    pub const KMTQAITYPE_NODEPERFDATA: i32 = 61;
    pub const KMTQAITYPE_ADAPTERPERFDATA: i32 = 62;
    pub const KMTQAITYPE_ADAPTERPERFDATA_CAPS: i32 = 63;
    pub const KMTQAITYPE_DRIVER_DESCRIPTION: i32 = 65;
    /// `DXGK_ENGINE_TYPE_3D`.
    pub const ENGINE_TYPE_3D: i32 = 1;
    /// `D3DKMT_ADAPTERTYPE.SoftwareDevice` (bit 2).
    pub const ADAPTER_TYPE_SOFTWARE: u32 = 1 << 2;
    /// `D3DKMT_ADAPTERTYPE.HybridDiscrete` (bit 4).
    pub const ADAPTER_TYPE_HYBRID_DISCRETE: u32 = 1 << 4;
    /// `D3DKMT_ADAPTERTYPE.HybridIntegrated` (bit 5).
    pub const ADAPTER_TYPE_HYBRID_INTEGRATED: u32 = 1 << 5;

    /// `LUID`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Luid {
        pub low_part: u32,
        pub high_part: i32,
    }

    /// `D3DKMT_ADAPTERINFO`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct AdapterInfo {
        pub h_adapter: Handle,
        pub adapter_luid: Luid,
        pub num_of_sources: u32,
        pub precise_present_regions_preferred: i32,
    }

    /// `D3DKMT_ENUMADAPTERS2`.
    #[repr(C)]
    pub struct EnumAdapters2 {
        pub num_adapters: u32,
        pub adapters: *mut AdapterInfo,
    }

    /// `D3DKMT_QUERYADAPTERINFO`.
    #[repr(C)]
    pub struct QueryAdapterInfo {
        pub h_adapter: Handle,
        pub kind: i32,
        pub private_driver_data: *mut core::ffi::c_void,
        pub private_driver_data_size: u32,
    }

    /// `D3DKMT_CLOSEADAPTER`.
    #[repr(C)]
    pub struct CloseAdapter {
        pub h_adapter: Handle,
    }

    /// `D3DKMT_ADAPTER_PERFDATA`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct AdapterPerfData {
        pub physical_adapter_index: u32,
        /// Hz.
        pub memory_frequency: u64,
        pub max_memory_frequency: u64,
        pub max_memory_frequency_oc: u64,
        pub memory_bandwidth: u64,
        pub pcie_bandwidth: u64,
        pub fan_rpm: u32,
        /// Tenths of a percent.
        pub power: u32,
        /// Tenths of a degree Celsius.
        pub temperature: u32,
        pub power_state_override: u8,
    }

    /// `D3DKMT_ADAPTER_PERFDATACAPS`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct AdapterPerfDataCaps {
        pub physical_adapter_index: u32,
        pub max_memory_bandwidth: u64,
        pub max_pcie_bandwidth: u64,
        pub max_fan_rpm: u32,
        pub temperature_max: u32,
        pub temperature_warning: u32,
    }

    /// `D3DKMT_NODE_PERFDATA`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct NodePerfData {
        pub node_ordinal: u32,
        pub physical_adapter_index: u32,
        /// Hz.
        pub frequency: u64,
        pub max_frequency: u64,
        pub max_frequency_oc: u64,
        pub voltage: u32,
        pub voltage_max: u32,
        pub voltage_max_oc: u32,
        pub max_transition_latency: u64,
    }

    /// `D3DKMT_NODEMETADATA`, with `DXGK_NODEMETADATA` (packed) flattened in.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct NodeMetadata {
        /// The node ordinal in the low word, the physical adapter in the high one.
        pub node_ordinal_and_adapter_index: u32,
        pub engine_type: i32,
        pub friendly_name: [u16; 32],
        pub flags: u32,
        pub gpu_mmu_supported: u8,
        pub io_mmu_supported: u8,
    }

    /// `D3DKMT_QUERY_DEVICE_IDS`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct QueryDeviceIds {
        pub physical_adapter_index: u32,
        pub vendor_id: u32,
        pub device_id: u32,
        pub sub_vendor_id: u32,
        pub sub_system_id: u32,
        pub revision_id: u32,
        pub bus_type: u32,
    }

    /// `D3DKMT_ADAPTERADDRESS`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct AdapterAddress {
        pub bus_number: u32,
        pub device_number: u32,
        pub function_number: u32,
    }

    /// `D3DKMT_SEGMENTSIZEINFO`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct SegmentSizeInfo {
        pub dedicated_video_memory_size: u64,
        pub dedicated_system_memory_size: u64,
        pub shared_system_memory_size: u64,
    }

    /// `D3DKMT_ADAPTERREGISTRYINFO`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct AdapterRegistryInfo {
        pub adapter_string: [u16; 260],
        pub bios_string: [u16; 260],
        pub dac_type: [u16; 260],
        pub chip_type: [u16; 260],
    }

    /// `D3DKMT_DRIVER_DESCRIPTION`: the name Device Manager shows.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DriverDescription {
        pub driver_description: [u16; 4096],
    }

    #[cfg(windows)]
    #[link(name = "gdi32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
    unsafe extern "system" {
        pub fn D3DKMTEnumAdapters2(enum_adapters: *mut EnumAdapters2) -> NtStatus;
        pub fn D3DKMTQueryAdapterInfo(query: *const QueryAdapterInfo) -> NtStatus;
        pub fn D3DKMTCloseAdapter(close: *const CloseAdapter) -> NtStatus;
    }
}

/// How many graphics handles (`D3DKMT_HANDLE`) a process can have. Once they are used
/// up nothing in it can open a graphics adapter any more: NVAPI, DXGI and Direct3D fail
/// until the process ends.
pub const GRAPHICS_HANDLES_MAX: u32 = 1 << 24;

/// The place of `handle` in its process's table: bits 6 to 29. (Not in Microsoft's
/// documentation; measured with handles opened one after the other.)
#[cfg_attr(not(windows), allow(dead_code))]
fn table_place(handle: u32) -> u32 {
    (handle >> 6) & (GRAPHICS_HANDLES_MAX - 1)
}

/// About how many graphics handles this process has open: a new one's place in the
/// table, which fills up from the start. `None` where there is no such table, or when
/// not even one more can be opened.
pub fn graphics_handles() -> Option<u32> {
    #[cfg(windows)]
    return imp::graphics_handles();
    #[cfg(not(windows))]
    None
}

/// Whether Windows lists a discrete AMD graphics card: AMD's ADLX has nothing to
/// offer without one. A Ryzen's own graphics (AMD's vendor id too) doesn't count.
/// Always `false` off Windows.
pub fn amd_card_listed() -> bool {
    #[cfg(windows)]
    return imp::amd_card_listed();
    #[cfg(not(windows))]
    false
}

/// Whether an adapter with PCI vendor `vendor`, `D3DKMT_ADAPTERTYPE` bits
/// `kind` and a fan of at most `max_fan_rpm` is a discrete AMD card: one a
/// hybrid laptop names discrete, or otherwise one with a fan of its own. A
/// processor's graphics has none (and a hybrid laptop names it integrated).
#[cfg_attr(not(windows), allow(dead_code))]
fn discrete_amd(vendor: u32, kind: u32, max_fan_rpm: u32) -> bool {
    if vendor != 0x1002 || kind & sys::ADAPTER_TYPE_SOFTWARE != 0 {
        return false;
    }
    if kind & sys::ADAPTER_TYPE_HYBRID_DISCRETE != 0 {
        return true;
    }
    kind & sys::ADAPTER_TYPE_HYBRID_INTEGRATED == 0 && max_fan_rpm > 0
}

#[cfg(windows)]
pub(crate) use imp::D3dkmtSource;

#[cfg(windows)]
mod imp {
    use super::sys::{self, Handle};
    use super::{SKIPPED_VENDORS, Sample, adapter_key, map_adapter};
    use crate::poller::BlockingSource;
    use candela_core::SensorReading;
    use std::time::{Duration, Instant};

    /// How often the adapters are looked for again (an eGPU, a driver update).
    const RESCAN_EVERY: Duration = Duration::from_secs(30);
    /// More engines than any GPU has.
    const MAX_NODES: u32 = 64;

    /// Asks the kernel for one piece of adapter information.
    fn query<T: Copy>(handle: Handle, kind: i32, data: &mut T) -> Result<(), sys::NtStatus> {
        let q = sys::QueryAdapterInfo {
            h_adapter: handle,
            kind,
            private_driver_data: (data as *mut T).cast(),
            private_driver_data_size: size_of::<T>() as u32,
        };
        // SAFETY: `data` is the structure `kind` asks for, writable and as large as
        // stated; the handle is open.
        let status = unsafe { sys::D3DKMTQueryAdapterInfo(&q) };
        if status >= 0 { Ok(()) } else { Err(status) }
    }

    fn wide_string(w: &[u16]) -> String {
        let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
        String::from_utf16_lossy(&w[..end]).trim().to_string()
    }

    struct Adapter {
        handle: Handle,
        key: String,
        name: String,
        vram_bytes: u64,
        has_fan: bool,
        /// The ordinal of the 3D engine, for the core clock.
        node_3d: Option<u32>,
        /// PCI vendor and device id, for the debug log.
        ids: (u32, u32),
    }

    impl Drop for Adapter {
        fn drop(&mut self) {
            // SAFETY: opened by D3DKMTEnumAdapters2, closed once.
            unsafe {
                sys::D3DKMTCloseAdapter(&sys::CloseAdapter {
                    h_adapter: self.handle,
                })
            };
        }
    }

    impl Adapter {
        fn sample(&self) -> Result<Sample, sys::NtStatus> {
            let mut perf = sys::AdapterPerfData::default();
            query(self.handle, sys::KMTQAITYPE_ADAPTERPERFDATA, &mut perf)?;
            let core_hz = self.node_3d.map_or(0, |ordinal| {
                let mut node = sys::NodePerfData {
                    node_ordinal: ordinal,
                    ..Default::default()
                };
                query(self.handle, sys::KMTQAITYPE_NODEPERFDATA, &mut node)
                    .map_or(0, |()| node.frequency)
            });
            Ok(Sample {
                temperature_dc: perf.temperature,
                fan_rpm: perf.fan_rpm,
                has_fan: self.has_fan,
                power_permille: perf.power,
                memory_hz: perf.memory_frequency,
                core_hz,
            })
        }
    }

    fn name_of(handle: Handle, vendor: u32) -> String {
        let mut desc = sys::DriverDescription {
            driver_description: [0; 4096],
        };
        if query(handle, sys::KMTQAITYPE_DRIVER_DESCRIPTION, &mut desc).is_ok() {
            let name = wide_string(&desc.driver_description);
            if !name.is_empty() {
                return name;
            }
        }
        let mut reg = sys::AdapterRegistryInfo {
            adapter_string: [0; 260],
            bios_string: [0; 260],
            dac_type: [0; 260],
            chip_type: [0; 260],
        };
        if query(handle, sys::KMTQAITYPE_ADAPTERREGISTRYINFO, &mut reg).is_ok() {
            let name = wide_string(&reg.adapter_string);
            if !name.is_empty() {
                return name;
            }
        }
        match vendor {
            0x1002 => "AMD GPU".into(),
            0x8086 => "Intel GPU".into(),
            _ => format!("GPU {vendor:04x}"),
        }
    }

    /// The first engine of the 3D kind.
    fn node_3d(handle: Handle) -> Option<u32> {
        (0..MAX_NODES).find_map(|ordinal| {
            let mut meta = sys::NodeMetadata {
                node_ordinal_and_adapter_index: ordinal,
                engine_type: 0,
                friendly_name: [0; 32],
                flags: 0,
                gpu_mmu_supported: 0,
                io_mmu_supported: 0,
            };
            match query(handle, sys::KMTQAITYPE_NODEMETADATA, &mut meta) {
                Ok(()) if meta.engine_type == sys::ENGINE_TYPE_3D => Some(Some(ordinal)),
                Ok(()) => None,
                // Past the last node.
                Err(_) => Some(None),
            }
        })?
    }

    /// Opens every adapter once. Each handle is the caller's to close.
    fn open_all() -> Vec<sys::AdapterInfo> {
        let mut list = sys::EnumAdapters2 {
            num_adapters: 0,
            adapters: std::ptr::null_mut(),
        };
        // SAFETY: with no array the call only counts the adapters.
        if unsafe { sys::D3DKMTEnumAdapters2(&mut list) } < 0 || list.num_adapters == 0 {
            return Vec::new();
        }
        let mut infos = vec![sys::AdapterInfo::default(); list.num_adapters as usize];
        list.adapters = infos.as_mut_ptr();
        // SAFETY: an array of `num_adapters` entries; the call opens a handle in each.
        if unsafe { sys::D3DKMTEnumAdapters2(&mut list) } < 0 {
            return Vec::new();
        }
        infos.truncate(list.num_adapters as usize);
        infos
    }

    /// See [`super::amd_card_listed`].
    pub(super) fn amd_card_listed() -> bool {
        let mut found = false;
        for info in open_all() {
            if !found {
                let mut ids = sys::QueryDeviceIds::default();
                let mut kind = 0u32;
                let mut caps = sys::AdapterPerfDataCaps::default();
                if query(info.h_adapter, sys::KMTQAITYPE_PHYSICALADAPTERDEVICEIDS, &mut ids).is_ok()
                    && query(info.h_adapter, sys::KMTQAITYPE_ADAPTERTYPE, &mut kind).is_ok()
                {
                    let _ = query(info.h_adapter, sys::KMTQAITYPE_ADAPTERPERFDATA_CAPS, &mut caps);
                    found = super::discrete_amd(ids.vendor_id, kind, caps.max_fan_rpm);
                }
            }
            // SAFETY: opened just now, closed once.
            unsafe { sys::D3DKMTCloseAdapter(&sys::CloseAdapter { h_adapter: info.h_adapter }) };
        }
        found
    }

    /// See [`super::graphics_handles`].
    pub(super) fn graphics_handles() -> Option<u32> {
        let opened = open_all();
        let last = opened.iter().map(|info| super::table_place(info.h_adapter)).max();
        for info in opened {
            // SAFETY: opened just now, closed once.
            unsafe { sys::D3DKMTCloseAdapter(&sys::CloseAdapter { h_adapter: info.h_adapter }) };
        }
        last
    }

    /// Opens every adapter and keeps those that report performance data and
    /// aren't NVIDIA's or a software adapter.
    fn scan() -> Vec<Adapter> {
        let infos = open_all();
        let mut seen: Vec<(u32, u32)> = Vec::new();
        let mut out = Vec::new();
        for info in infos {
            // Closed on drop, also when the adapter is left out below.
            let mut adapter = Adapter {
                handle: info.h_adapter,
                key: String::new(),
                name: String::new(),
                vram_bytes: 0,
                has_fan: false,
                node_3d: None,
                ids: (0, 0),
            };
            let mut ids = sys::QueryDeviceIds::default();
            if query(
                adapter.handle,
                sys::KMTQAITYPE_PHYSICALADAPTERDEVICEIDS,
                &mut ids,
            )
            .is_err()
                || SKIPPED_VENDORS.contains(&ids.vendor_id)
            {
                continue;
            }
            let mut kind = 0u32;
            if query(adapter.handle, sys::KMTQAITYPE_ADAPTERTYPE, &mut kind).is_ok()
                && kind & sys::ADAPTER_TYPE_SOFTWARE != 0
            {
                continue;
            }
            // Only adapters whose driver answers with performance data.
            let mut perf = sys::AdapterPerfData::default();
            if query(adapter.handle, sys::KMTQAITYPE_ADAPTERPERFDATA, &mut perf).is_err() {
                continue;
            }
            let mut address = sys::AdapterAddress::default();
            let location = query(adapter.handle, sys::KMTQAITYPE_ADAPTERADDRESS, &mut address)
                .ok()
                .map(|()| {
                    (
                        address.bus_number,
                        address.device_number,
                        address.function_number,
                    )
                });
            let nth = seen
                .iter()
                .filter(|&&s| s == (ids.vendor_id, ids.device_id))
                .count();
            seen.push((ids.vendor_id, ids.device_id));
            adapter.key = adapter_key(location, ids.vendor_id, ids.device_id, nth);
            adapter.name = crate::gpu_name::display_name(&name_of(adapter.handle, ids.vendor_id));
            adapter.ids = (ids.vendor_id, ids.device_id);
            let mut segments = sys::SegmentSizeInfo::default();
            if query(
                adapter.handle,
                sys::KMTQAITYPE_GETSEGMENTSIZE,
                &mut segments,
            )
            .is_ok()
            {
                adapter.vram_bytes = segments.dedicated_video_memory_size;
            }
            let mut caps = sys::AdapterPerfDataCaps::default();
            adapter.has_fan = query(
                adapter.handle,
                sys::KMTQAITYPE_ADAPTERPERFDATA_CAPS,
                &mut caps,
            )
            .is_ok()
                && caps.max_fan_rpm > 0;
            adapter.node_3d = node_3d(adapter.handle);
            out.push(adapter);
        }
        out
    }

    pub(crate) struct D3dkmtSource {
        adapters: Vec<Adapter>,
        /// When the adapters were last looked for; `None`: on the next poll (`Instant`
        /// can't go back before the PC's start, so a time that far back can't say it).
        last_scan: Option<Instant>,
        /// The adapters' keys and names as last logged.
        listed: Vec<(String, String)>,
        /// What the adapters report has been written to the debug log since the
        /// list last changed (written the first time the debug log is on).
        dumped: bool,
    }

    impl D3dkmtSource {
        /// `None` when no adapter other than NVIDIA's reports performance data.
        pub(crate) fn open() -> Option<Self> {
            let adapters = scan();
            if adapters.is_empty() {
                tracing::info!("GPU counters: no AMD, Intel or other graphics card reports them");
                return None;
            }
            let mut src = Self {
                adapters,
                last_scan: Some(Instant::now()),
                listed: Vec::new(),
                dumped: false,
            };
            src.note_list();
            Some(src)
        }

        /// Logs the adapters when they differ from the last list (the rescan every
        /// 30 seconds finds the same ones nearly always).
        fn note_list(&mut self) {
            let now: Vec<(String, String)> =
                self.adapters.iter().map(|a| (a.key.clone(), a.name.clone())).collect();
            if now != self.listed {
                let names: Vec<String> = now.iter().map(|(k, n)| format!("{n} ({k})")).collect();
                if names.is_empty() {
                    tracing::info!("GPU counters: no adapter reports them any more");
                } else {
                    tracing::info!("GPU counters: {}", names.join(", "));
                }
                self.listed = now;
                self.dumped = false;
            }
        }

        /// Writes each adapter's raw values to the debug log.
        fn dump(&self) {
            for a in &self.adapters {
                let sample = a.sample();
                tracing::debug!(
                    "GPU counters dump: {} ({}) PCI ids {:04x}:{:04x}, dedicated memory {} MB, fan reported {}, 3D engine {:?}: {:?}",
                    a.name,
                    a.key,
                    a.ids.0,
                    a.ids.1,
                    a.vram_bytes >> 20,
                    a.has_fan,
                    a.node_3d,
                    sample,
                );
            }
        }
    }

    impl BlockingSource for D3dkmtSource {
        fn name(&self) -> &str {
            "Windows GPU counters"
        }

        fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
            if self.last_scan.is_none_or(|t| t.elapsed() >= RESCAN_EVERY) {
                // Close the old handles before opening new ones.
                self.adapters.clear();
                self.adapters = scan();
                self.last_scan = Some(Instant::now());
                self.note_list();
            }
            // The debug log may be turned on long after the start.
            if !self.dumped && tracing::enabled!(tracing::Level::DEBUG) {
                self.dumped = true;
                self.dump();
            }
            let mut out = Vec::new();
            let mut failed = None;
            for a in &self.adapters {
                match a.sample() {
                    Ok(s) => out.extend(map_adapter(&a.key, &a.name, a.vram_bytes, &s)),
                    Err(status) => failed = Some(format!("{}: status {status:#010x}", a.name)),
                }
            }
            if let Some(e) = failed {
                // Look for the adapters again on the next poll.
                self.last_scan = None;
                if out.is_empty() {
                    anyhow::bail!("{e}");
                }
                tracing::debug!("GPU counters: {e}");
            }
            Ok(out)
        }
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
    fn a_handles_place_in_the_table() {
        // Two opened one after the other on Windows 11; the top bits are no part of it.
        assert_eq!(table_place(0x4000_0A00), 40);
        assert_eq!(table_place(0x8000_0A40), 41);
        assert_eq!(table_place(u32::MAX), GRAPHICS_HANDLES_MAX - 1);
        if cfg!(not(windows)) {
            assert_eq!(graphics_handles(), None);
            return;
        }
        // (None without any graphics adapter.) Looking leaves nothing behind.
        if let Some(first) = graphics_handles() {
            let mut last = first;
            for _ in 0..2000 {
                last = graphics_handles().unwrap();
            }
            assert!(first < 100_000 && last < first + 200, "{first}, then {last}");
        }
    }

    /// A Radeon card counts; a Ryzen's own graphics, another maker's card and a
    /// software adapter don't.
    #[test]
    fn only_a_discrete_amd_card_counts() {
        use sys::{ADAPTER_TYPE_HYBRID_DISCRETE as DISCRETE, ADAPTER_TYPE_HYBRID_INTEGRATED as INTEGRATED};
        const RENDER_AND_DISPLAY: u32 = 0b11;
        assert!(discrete_amd(0x1002, RENDER_AND_DISPLAY, 3300));
        assert!(discrete_amd(0x1002, DISCRETE, 0), "a laptop's Radeon");
        assert!(!discrete_amd(0x1002, RENDER_AND_DISPLAY, 0), "a desktop Ryzen's graphics");
        assert!(!discrete_amd(0x1002, INTEGRATED | RENDER_AND_DISPLAY, 3300), "a laptop Ryzen's graphics");
        assert!(!discrete_amd(0x10de, RENDER_AND_DISPLAY, 3300));
        assert!(!discrete_amd(0x1002, sys::ADAPTER_TYPE_SOFTWARE, 3300));
        if cfg!(not(windows)) {
            assert!(!amd_card_listed());
        }
    }

    #[test]
    fn maps_what_the_driver_reports() {
        let s = Sample {
            temperature_dc: 613,
            fan_rpm: 1450,
            has_fan: true,
            power_permille: 875,
            memory_hz: 2_500_000_000,
            core_hz: 2_904_000_000,
        };
        let r = map_adapter("pci-3-0-0", "AMD Radeon RX 9070 XT", 16 << 30, &s);
        assert!(r.iter().all(|x| x.hardware == "AMD Radeon RX 9070 XT"));
        let t = find(&r, "d3dkmt/pci-3-0-0/temp");
        assert_eq!(
            (t.value, t.kind, t.unit.as_str()),
            (61.3, SensorKind::Temperature, "°C")
        );
        assert_eq!(find(&r, "d3dkmt/pci-3-0-0/clock_graphics").value, 2904.0);
        assert_eq!(find(&r, "d3dkmt/pci-3-0-0/clock_memory").value, 2500.0);
        let p = find(&r, "d3dkmt/pci-3-0-0/power_load");
        assert_eq!((p.value, p.unit.as_str()), (87.5, "%"));
        assert_eq!(find(&r, "d3dkmt/pci-3-0-0/fan_rpm").value, 1450.0);
        assert_eq!(find(&r, "d3dkmt/pci-3-0-0/vram_total").value, 16.0);
    }

    #[test]
    fn leaves_out_what_the_driver_doesnt_report() {
        // An integrated GPU: no temperature, no fan, nothing dedicated.
        let s = Sample {
            memory_hz: 3_200_000_000,
            ..Sample::default()
        };
        let r = map_adapter("pci-0-2-0", "Intel UHD Graphics 770", 0, &s);
        let ids: Vec<&str> = r.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["d3dkmt/pci-0-2-0/clock_memory"]);
        // A fan standing still is still a reading where the card has a fan.
        let r = map_adapter(
            "pci-3-0-0",
            "AMD Radeon RX 7900 XTX",
            0,
            &Sample {
                has_fan: true,
                ..Sample::default()
            },
        );
        assert_eq!(find(&r, "d3dkmt/pci-3-0-0/fan_rpm").value, 0.0);
    }

    /// `gpu.temp` and friends come from the discrete card, and NVML wins over them.
    #[test]
    fn the_discrete_card_gives_the_gpu_signals() {
        let get = |out: &[(String, f32)], name: &str| {
            out.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
        };
        let igpu = Sample {
            temperature_dc: 450,
            core_hz: 1_500_000_000,
            ..Sample::default()
        };
        let dgpu = Sample {
            temperature_dc: 613,
            power_permille: 875,
            core_hz: 2_904_000_000,
            has_fan: true,
            ..Sample::default()
        };
        let mut readings = map_adapter("pci-0-2-0", "AMD Radeon(TM) Graphics", 512 << 20, &igpu);
        readings.extend(map_adapter(
            "pci-3-0-0",
            "AMD Radeon RX 9070 XT",
            16 << 30,
            &dgpu,
        ));
        let out = crate::aliases(&readings);
        assert_eq!(get(&out, "gpu.temp"), Some(61.3));
        assert_eq!(get(&out, "gpu.clock"), Some(2904.0));
        assert_eq!(get(&out, "gpu.power_load"), Some(87.5));

        readings.push(SensorReading::new(
            "nvml/pci-1-0-0/temp",
            "NVIDIA GeForce RTX 5090",
            SensorKind::Temperature,
            "GPU core",
            70.0,
        ));
        assert_eq!(get(&crate::aliases(&readings), "gpu.temp"), Some(70.0));
    }

    #[test]
    fn keys_prefer_the_pci_location() {
        assert_eq!(adapter_key(Some((3, 0, 0)), 0x1002, 0x7550, 0), "pci-3-0-0");
        assert_eq!(adapter_key(None, 0x8086, 0xa780, 1), "8086-a780-1");
        assert!(SKIPPED_VENDORS.contains(&0x10de) && SKIPPED_VENDORS.contains(&0x1414));
    }

    /// The sizes `d3dkmthk.h` gives (64-bit), so the kernel reads and writes
    /// exactly the structures it expects.
    #[test]
    fn structures_have_the_headers_sizes() {
        use std::mem::{offset_of, size_of};
        assert_eq!(size_of::<sys::AdapterInfo>(), 20);
        assert_eq!(size_of::<sys::EnumAdapters2>(), 16);
        assert_eq!(size_of::<sys::QueryAdapterInfo>(), 24);
        assert_eq!(size_of::<sys::AdapterPerfData>(), 64);
        assert_eq!(offset_of!(sys::AdapterPerfData, fan_rpm), 48);
        assert_eq!(offset_of!(sys::AdapterPerfData, temperature), 56);
        assert_eq!(size_of::<sys::AdapterPerfDataCaps>(), 40);
        assert_eq!(offset_of!(sys::AdapterPerfDataCaps, max_fan_rpm), 24);
        assert_eq!(size_of::<sys::NodePerfData>(), 56);
        assert_eq!(offset_of!(sys::NodePerfData, frequency), 8);
        assert_eq!(size_of::<sys::NodeMetadata>(), 80);
        assert_eq!(offset_of!(sys::NodeMetadata, engine_type), 4);
        assert_eq!(size_of::<sys::QueryDeviceIds>(), 28);
        assert_eq!(size_of::<sys::AdapterAddress>(), 12);
        assert_eq!(size_of::<sys::SegmentSizeInfo>(), 24);
        assert_eq!(size_of::<sys::AdapterRegistryInfo>(), 2080);
        assert_eq!(size_of::<sys::DriverDescription>(), 8192);
    }
}
