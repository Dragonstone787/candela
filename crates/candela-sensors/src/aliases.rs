//! Friendly signals (`cpu.temp`, `gpu.power`, `wireview.current_max`, ...)
//! derived from the raw readings of all sources.
//!
//! Each alias takes its value from the best source that has it:
//!
//! 1. Candela's own sources: system load, NVML (first NVIDIA GPU; on Windows with
//!    NVAPI's hot spot and memory junction), RAPL, the WireView serial source,
//!    ASUS Power Detector+ (first card), the CPU temperature through PawnIO (Windows),
//!    Windows' GPU counters and AMD's ADL (the hot spot and memory temperatures,
//!    load, power, fan and VRAM of an AMD card on Windows; below NVML). Where a
//!    PC has an integrated GPU next to a graphics card, the card's readings count;
//!    each drive's speed, temperature and health (Windows) and the volumes; the
//!    network adapters' speeds;
//! 2. Linux hwmon (k10temp/coretemp/zenpower, amdgpu, nouveau, wireviewd's chip,
//!    the drives' chips);
//! 3. HWiNFO, then LibreHardwareMonitor (mostly Windows).
//!
//! So on Windows `cpu.temp` comes from PawnIO while that works and from HWiNFO
//! or LibreHardwareMonitor otherwise; all three read the same Tctl register on
//! AMD processors, so the value doesn't jump when one of them starts or stops.
//!
//! Within one priority several readings can be combined (the hottest WireView
//! sensor, the average of core clocks).

use candela_core::{SensorKind, SensorReading, SignalDesc};

/// An alias. The published ones come first; the rest are helpers for derived values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum A {
    CpuTemp,
    CpuLoad,
    CpuPower,
    CpuClock,
    GpuTemp,
    GpuHotspot,
    GpuVramTemp,
    GpuLoad,
    GpuPower,
    GpuPowerLoad,
    GpuClock,
    GpuVramLoad,
    GpuFan,
    MemLoad,
    WvPower,
    WvCurrent,
    WvCurrentMax,
    WvImbalance,
    WvVoltage,
    WvTemp,
    WvFault,
    GpuPinCurrentMax,
    GpuPinsIdle,
    GpuConnectorPower,
    DiskTemp,
    DiskTempLoad,
    DiskFault,
    DiskUsed,
    DiskRead,
    DiskWrite,
    NetDown,
    NetUp,
    BatteryLowest,
    // Helpers, not published.
    GpuPowerLimit,
    GpuVramUsed,
    GpuVramTotal,
    WvPinAvg,
}

const PUBLISHED: usize = A::BatteryLowest as usize + 1;
const ALL: usize = A::WvPinAvg as usize + 1;

struct Def {
    name: &'static str,
    description: &'static str,
    unit: &'static str,
    range: [f32; 2],
}

const fn def(
    name: &'static str,
    description: &'static str,
    unit: &'static str,
    range: [f32; 2],
) -> Def {
    Def {
        name,
        description,
        unit,
        range,
    }
}

/// The published aliases, in the order of [`A`].
const DEFS: [Def; PUBLISHED] = [
    def(
        "cpu.temp",
        "CPU temperature (Tctl/Tdie or package)",
        "°C",
        [30.0, 95.0],
    ),
    def("cpu.load", "CPU load, all cores", "%", [0.0, 100.0]),
    def("cpu.power", "CPU package power", "W", [0.0, 200.0]),
    def(
        "cpu.clock",
        "Average CPU core clock",
        "MHz",
        [1000.0, 5500.0],
    ),
    def("gpu.temp", "GPU temperature", "°C", [30.0, 90.0]),
    def(
        "gpu.hotspot",
        "GPU hot spot temperature",
        "°C",
        [30.0, 105.0],
    ),
    def(
        "gpu.vram_temp",
        "GPU memory (VRAM) temperature",
        "°C",
        [30.0, 100.0],
    ),
    def("gpu.load", "GPU load", "%", [0.0, 100.0]),
    def("gpu.power", "GPU power draw", "W", [0.0, 600.0]),
    def(
        "gpu.power_load",
        "GPU power draw in percent of its power limit",
        "%",
        [0.0, 100.0],
    ),
    def("gpu.clock", "GPU core clock", "MHz", [0.0, 3000.0]),
    def(
        "gpu.vram_load",
        "GPU memory (VRAM) in use",
        "%",
        [0.0, 100.0],
    ),
    def("gpu.fan", "GPU fan speed", "%", [0.0, 100.0]),
    def("mem.load", "System memory in use", "%", [0.0, 100.0]),
    def(
        "wireview.power",
        "WireView: power through the 12V-2x6 cable",
        "W",
        [0.0, 600.0],
    ),
    def(
        "wireview.current",
        "WireView: total 12V current",
        "A",
        [0.0, 50.0],
    ),
    def(
        "wireview.current_max",
        "WireView: highest current on any 12V pin (pins are rated 9.5 A)",
        "A",
        [0.0, 10.0],
    ),
    def(
        "wireview.imbalance",
        "WireView: how far the busiest pin is above the average pin current",
        "%",
        [0.0, 100.0],
    ),
    def(
        "wireview.voltage",
        "WireView: average 12V pin voltage",
        "V",
        [11.4, 12.6],
    ),
    def(
        "wireview.temp",
        "WireView: hottest temperature sensor",
        "°C",
        [25.0, 80.0],
    ),
    def(
        "wireview.fault",
        "WireView: 1 while the device reports a fault, else 0",
        "",
        [0.0, 1.0],
    ),
    def(
        "gpu.pin_current_max",
        "ASUS Power Detector+: highest current on any 12V pin of the graphics card (ASUS warns above 9.2 A)",
        "A",
        [0.0, 10.0],
    ),
    def(
        "gpu.pins_idle",
        "ASUS Power Detector+: 12V pins of the graphics card without current while the others carry much",
        "",
        [0.0, 6.0],
    ),
    def(
        "gpu.connector_power",
        "ASUS Power Detector+: power through the graphics card's 12V-2x6 connector",
        "W",
        [0.0, 600.0],
    ),
    def("disk.temp", "Drives: temperature of the hottest", "°C", [25.0, 80.0]),
    def(
        "disk.temp_load",
        "Drives: temperature of the one closest to its limit, in percent of the limit",
        "%",
        [0.0, 100.0],
    ),
    def("disk.fault", "Drives: 1 while one reports bad health, else 0", "", [0.0, 1.0]),
    def("disk.used", "Drives: how full the fullest volume is", "%", [0.0, 100.0]),
    def("disk.read", "Drives: read speed, all together", "MB/s", [0.0, 2000.0]),
    def("disk.write", "Drives: write speed, all together", "MB/s", [0.0, 2000.0]),
    def("net.down", "Network: download speed, all adapters together", "Mbit/s", [0.0, 1000.0]),
    def("net.up", "Network: upload speed, all adapters together", "Mbit/s", [0.0, 1000.0]),
    // From no reading here: the service knows the devices (`batteries.rs`).
    def("battery.lowest", "Wireless devices: the lowest battery of those in use and not charging", "%", [0.0, 100.0]),
];

/// Descriptions of the friendly signals, for the UI's binding picker.
pub fn alias_catalog() -> Vec<SignalDesc> {
    DEFS.iter()
        .map(|d| SignalDesc {
            name: d.name.to_string(),
            description: d.description.to_string(),
            unit: d.unit.to_string(),
            range: d.range,
        })
        .collect()
}

// Priorities: lower wins.
const NATIVE: u8 = 0;
const NATIVE_ALT: u8 = 1;
/// Below the other readings of Candela's own sources (AMD's chip power where the
/// card doesn't report its board's).
const NATIVE_LAST: u8 = 2;
const HWMON: u8 = 3;
const HWMON_ALT: u8 = 4;
const HWINFO: u8 = 5;
const HWINFO_ALT: u8 = 6;
const LHM: u8 = 7;
const LHM_ALT: u8 = 8;
/// Below every other source: the system's processor clock on Windows.
const LAST_RESORT: u8 = 9;
const EMPTY: u8 = u8::MAX;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Agg {
    First,
    Max,
    /// The highest of several devices': all of them are its sources, as it is now one's
    /// and now another's.
    MaxOfAll,
    Avg,
    Sum,
}

#[derive(Clone, Copy)]
struct Slot {
    prio: u8,
    agg: Agg,
    n: u32,
    value: f64,
}

impl Slot {
    const EMPTY: Slot = Slot {
        prio: EMPTY,
        agg: Agg::First,
        n: 0,
        value: 0.0,
    };

    fn offer(&mut self, prio: u8, agg: Agg, value: f64) {
        if !value.is_finite() || prio > self.prio {
            return;
        }
        if prio < self.prio {
            *self = Slot {
                prio,
                agg,
                n: 1,
                value,
            };
            return;
        }
        match self.agg {
            Agg::First => {}
            Agg::Max | Agg::MaxOfAll => self.value = self.value.max(value),
            Agg::Avg | Agg::Sum => self.value += value,
        }
        self.n += 1;
    }

    fn get(&self) -> Option<f64> {
        if self.prio == EMPTY {
            return None;
        }
        Some(match self.agg {
            Agg::Avg => self.value / f64::from(self.n.max(1)),
            _ => self.value,
        })
    }
}

/// The slots, and for each the readings (their index in the list given) its
/// value comes from: the one taken, the highest for a maximum, every one of an
/// average or a sum.
struct Slots {
    slots: [Slot; ALL],
    from: Vec<Vec<usize>>,
    /// The index of the reading being offered.
    at: usize,
}

impl Slots {
    fn new() -> Self {
        Self {
            slots: [Slot::EMPTY; ALL],
            from: vec![Vec::new(); ALL],
            at: 0,
        }
    }

    fn offer(&mut self, alias: A, prio: u8, agg: Agg, value: f64) {
        let slot = &mut self.slots[alias as usize];
        let (was_prio, was_value) = (slot.prio, slot.value);
        slot.offer(prio, agg, value);
        if !value.is_finite() || prio > was_prio {
            return;
        }
        let from = &mut self.from[alias as usize];
        if prio < was_prio {
            from.clear();
            from.push(self.at);
            return;
        }
        match slot.agg {
            Agg::First => {}
            Agg::Max => {
                if value > was_value {
                    from.clear();
                    from.push(self.at);
                }
            }
            Agg::MaxOfAll | Agg::Avg | Agg::Sum => from.push(self.at),
        }
    }
    fn first(&mut self, alias: A, prio: u8, value: f64) {
        self.offer(alias, prio, Agg::First, value);
    }
    fn get(&self, alias: A) -> &Slot {
        &self.slots[alias as usize]
    }

    /// Offers a value made from two other slots: where it is taken, its readings
    /// are theirs.
    fn derived(&mut self, alias: A, prio: u8, value: f64, of: [A; 2]) {
        if !value.is_finite() || prio >= self.slots[alias as usize].prio {
            return;
        }
        self.slots[alias as usize].offer(prio, Agg::First, value);
        let from: Vec<usize> = of.iter().flat_map(|a| self.from[*a as usize].clone()).collect();
        self.from[alias as usize] = from;
    }
}

/// Which device counts when there are several, found in a first pass.
#[derive(Default)]
struct Primary<'a> {
    /// Chip key of the amdgpu with the most VRAM (the discrete card), else the first.
    amdgpu: Option<&'a str>,
    /// Serial of the first WireView of the serial source.
    wireview: Option<&'a str>,
    /// Chip key of the first wireviewd chip.
    wireview_hwmon: Option<&'a str>,
    /// LHM GPU such as `gpu-nvidia/0`, NVIDIA preferred.
    lhm_gpu: Option<&'a str>,
    /// Adapter key of the Windows GPU counters' card with the most VRAM.
    d3dkmt: Option<&'a str>,
    /// Card key of the ADL readings that count: the GPU counters' card where ADL
    /// has it, else the first.
    adl: Option<&'a str>,
    /// Key of the NVIDIA card NVML counts first (the lowest PCI location), whose
    /// readings give `gpu.temp` and the rest. While there is one, another card's hot
    /// spot and memory temperatures from ADL don't count.
    nvml: Option<&'a str>,
    /// Card key of the first ASUS Power Detector+.
    asus_power: Option<&'a str>,
    /// The number of the HWiNFO GPU (`GPU [#n]`) whose readings count.
    hwinfo_gpu: Option<u32>,
    /// An NVIDIA card counts (NVML has it, or had it and is to have it back): ADL's
    /// readings of another card are left out.
    nvml_held: bool,
    /// No amdgpu chip gives GPU signals: the card held is gone.
    amdgpu_off: bool,
}

/// The graphics card the GPU signals came from, kept while the service runs: while
/// it is gone (a driver restarting or being updated), `gpu.*` has no value instead
/// of another card's, so a cool integrated chip never answers for a hot card. A card
/// that ranks better and appears later (a driver that loads late) takes over.
#[derive(Debug, Default, Clone)]
pub struct GpuPin {
    nvml: Option<String>,
    d3dkmt: Option<String>,
    adl: Option<String>,
    amdgpu: Option<String>,
    lhm_gpu: Option<String>,
    hwinfo_gpu: Option<u32>,
}

/// Holds one source's pick: the first one is kept; another one only while the one
/// kept is there too (then it ranks better); while the kept one is gone, none.
/// Whether the kept one is gone.
fn hold<T: PartialEq + Clone>(kept: &mut Option<T>, pick: &mut Option<T>, there: impl Fn(&T) -> bool) -> bool {
    match (kept.as_ref(), pick.as_ref()) {
        (None, Some(p)) => *kept = Some(p.clone()),
        (Some(k), Some(p)) if k != p => {
            if there(k) {
                *kept = Some(p.clone());
            } else {
                *pick = None;
                return true;
            }
        }
        (Some(k), None) => return !there(k),
        _ => {}
    }
    false
}

impl GpuPin {
    fn apply<'a>(&mut self, p: &mut Primary<'a>, readings: &'a [SensorReading]) {
        let has = |prefix: &str, key: &str| {
            readings.iter().any(|r| {
                r.id.strip_prefix(prefix)
                    .and_then(|x| x.strip_prefix(key))
                    .is_some_and(|x| x.starts_with('/'))
            })
        };
        let mut nvml = p.nvml.map(str::to_string);
        let nvml_gone = hold(&mut self.nvml, &mut nvml, |k| has("nvml/", k));
        if nvml.is_none() {
            p.nvml = None;
        }
        p.nvml_held = self.nvml.is_some();
        let mut d = p.d3dkmt.map(str::to_string);
        hold(&mut self.d3dkmt, &mut d, |k| has("d3dkmt/", k));
        if d.is_none() {
            p.d3dkmt = None;
        }
        let mut a = p.adl.map(str::to_string);
        hold(&mut self.adl, &mut a, |k| has("adl/", k));
        if a.is_none() {
            p.adl = None;
        }
        let mut g = p.amdgpu.map(str::to_string);
        let amdgpu_gone = hold(&mut self.amdgpu, &mut g, |k| {
            readings.iter().any(|r| hwmon_parts(&r.id).is_some_and(|(key, chip, _)| chip == "amdgpu" && key == k))
        });
        if g.is_none() {
            p.amdgpu = None;
        }
        // An NVIDIA card gone: an AMD chip beside it doesn't stand in for it.
        p.amdgpu_off = amdgpu_gone || nvml_gone;
        let mut l = p.lhm_gpu.map(str::to_string);
        hold(&mut self.lhm_gpu, &mut l, |k| has("lhm/", k));
        if l.is_none() {
            p.lhm_gpu = None;
        }
        hold(&mut self.hwinfo_gpu, &mut p.hwinfo_gpu, |n| {
            readings.iter().any(|r| {
                r.id.starts_with("hwinfo/") && crate::gpu_name::hwinfo_gpu(&r.hardware).is_some_and(|(m, _)| m == *n)
            })
        });
    }
}

fn hwmon_parts(id: &str) -> Option<(&str, &str, &str)> {
    let rest = id.strip_prefix("hwmon/")?;
    let (key, attr) = rest.split_once('/')?;
    let chip = key.split('-').next().unwrap_or(key);
    Some((key, chip, attr))
}

/// How LHM's GPU `hw` (`gpu-amd/0`) ranks, lower first: NVIDIA, AMD, others,
/// and an integrated GPU (by its `name`) last.
fn lhm_gpu_rank(hw: &str, name: &str) -> u8 {
    if crate::gpu_name::looks_integrated(name) {
        3
    } else if hw.starts_with("gpu-nvidia/") {
        0
    } else if hw.starts_with("gpu-amd/") {
        1
    } else {
        2
    }
}

/// A `pci-<bus>-<device>-<function>` key as numbers, so bus 3 comes before bus
/// 21 (as text "pci-21" sorts first); other keys after every PCI one.
fn pci_order(key: &str) -> (u32, u32, u32, u32) {
    let mut parts = key.strip_prefix("pci-").into_iter().flat_map(|k| k.split('-'));
    let mut num = || parts.next().and_then(|p| p.parse().ok());
    match (num(), num(), num()) {
        (Some(b), Some(d), Some(f)) => (0, b, d, f),
        _ => (1, 0, 0, 0),
    }
}

impl<'a> Primary<'a> {
    fn find(readings: &'a [SensorReading]) -> Self {
        let mut p = Primary::default();
        let mut most_vram: Option<(&str, f64)> = None;
        let mut adl_rank = None;
        let mut lhm_rank = None;
        for r in readings {
            if let Some((key, chip, attr)) = hwmon_parts(&r.id) {
                if chip == "amdgpu" {
                    if p.amdgpu.is_none() {
                        p.amdgpu = Some(key);
                    }
                    if attr == "vram_total" && most_vram.is_none_or(|(_, v)| r.value > v) {
                        most_vram = Some((key, r.value));
                    }
                } else if chip.starts_with("wireview") && p.wireview_hwmon.is_none_or(|k| key < k) {
                    p.wireview_hwmon = Some(key);
                }
            } else if let Some(rest) = r.id.strip_prefix("adl/") {
                // Without the GPU counters: a graphics card before an integrated
                // GPU, then the lowest PCI location.
                let key = rest.split('/').next().unwrap_or(rest);
                let rank = (crate::gpu_name::looks_integrated(&r.hardware), pci_order(key));
                if adl_rank.is_none_or(|best| rank < best) {
                    adl_rank = Some(rank);
                    p.adl = Some(key);
                }
            } else if let Some(rest) = r.id.strip_prefix("asus_power/") {
                let key = rest.split('/').next().unwrap_or(rest);
                if p.asus_power.is_none_or(|k| key < k) {
                    p.asus_power = Some(key);
                }
            } else if let Some(rest) = r.id.strip_prefix("wireview/") {
                let serial = rest.split('/').next().unwrap_or(rest);
                if p.wireview.is_none_or(|s| serial < s) {
                    p.wireview = Some(serial);
                }
            } else if let Some(rest) = r.id.strip_prefix("lhm/")
                && rest.starts_with("gpu-")
            {
                let mut parts = rest.splitn(3, '/');
                let (Some(kind), Some(index)) = (parts.next(), parts.next()) else {
                    continue;
                };
                let hw = &rest[..kind.len() + 1 + index.len()];
                let rank = (lhm_gpu_rank(hw, &r.hardware), hw);
                if lhm_rank.is_none_or(|best| rank < best) {
                    lhm_rank = Some(rank);
                    p.lhm_gpu = Some(hw);
                }
            }
        }
        if let Some((key, _)) = most_vram {
            p.amdgpu = Some(key);
        }
        p.nvml = crate::nvml::first_nvml_card(readings.iter().map(|r| r.id.as_str()));
        p.d3dkmt = primary_windows_gpu(readings);
        p.hwinfo_gpu = primary_hwinfo_gpu(readings);
        if let Some(key) = p.d3dkmt
            && readings.iter().any(|r| r.id.strip_prefix("adl/").and_then(|x| x.split('/').next()) == Some(key))
        {
            p.adl = Some(key);
        }
        p.nvml_held = p.nvml.is_some();
        p
    }
}

/// The key of the Windows GPU counters' adapter whose readings give the GPU
/// signals (`pci-3-0-0`): a graphics card over an integrated GPU (by name), then
/// the one with the most dedicated memory, else the first. AMD's ADL readings of
/// the same key count with it.
pub fn primary_windows_gpu<'a>(readings: impl IntoIterator<Item = &'a SensorReading>) -> Option<&'a str> {
    // (key, is a graphics card, dedicated memory)
    let mut cards: Vec<(&str, bool, f64)> = Vec::new();
    for r in readings {
        let Some((key, attr)) = r.id.strip_prefix("d3dkmt/").and_then(|x| x.split_once('/')) else {
            continue;
        };
        let i = match cards.iter().position(|c| c.0 == key) {
            Some(i) => i,
            None => {
                cards.push((key, !crate::gpu_name::looks_integrated(&r.hardware), 0.0));
                cards.len() - 1
            }
        };
        if attr == "vram_total" {
            cards[i].2 = r.value;
        }
    }
    let mut best: Option<(&str, bool, f64)> = None;
    for c in cards {
        if best.is_none_or(|b| (c.1, c.2) > (b.1, b.2)) {
            best = Some(c);
        }
    }
    best.map(|c| c.0)
}

/// The number of the HWiNFO GPU (`GPU [#n]`) whose readings give the GPU signals:
/// the lowest-numbered one that isn't an integrated GPU, else the lowest.
pub fn primary_hwinfo_gpu<'a>(readings: impl IntoIterator<Item = &'a SensorReading>) -> Option<u32> {
    let mut best: Option<(bool, u32)> = None;
    for r in readings {
        if !r.id.starts_with("hwinfo/") {
            continue;
        }
        let Some((n, name)) = crate::gpu_name::hwinfo_gpu(&r.hardware) else {
            continue;
        };
        let rank = (crate::gpu_name::looks_integrated(name), n);
        if best.is_none_or(|b| rank < b) {
            best = Some(rank);
        }
    }
    best.map(|(_, n)| n)
}

/// Friendly signal names (`cpu.temp`, `gpu.power`, ...) derived from raw readings.
pub fn aliases(readings: &[SensorReading]) -> Vec<(String, f32)> {
    aliases_held(readings, &mut GpuPin::default())
}

/// [`aliases`], the GPU signals of the card `pin` holds only (see [`GpuPin`]).
pub fn aliases_held(readings: &[SensorReading], pin: &mut GpuPin) -> Vec<(String, f32)> {
    let s = fill(readings, pin);
    DEFS.iter()
        .enumerate()
        .filter_map(|(i, d)| s.slots[i].get().map(|v| (d.name.to_string(), v as f32)))
        .collect()
}

/// Friendly signals worked out from a reading, never that reading's own value, even with
/// one source: a share of a limit, or 0 and 1 from a bit mask.
pub fn is_worked_out(alias: &str) -> bool {
    matches!(alias, "disk.temp_load" | "disk.fault" | "wireview.fault" | "wireview.imbalance")
}

/// Which readings each friendly signal that has a value comes from, by id: the
/// one it takes (`cpu.temp` ← `hwmon/k10temp-pci-00c3/temp1`), the highest of a
/// maximum (of the drives' all, as it changes between them), every one of an average or a sum, both of a derived one
/// (`gpu.power_load` ← the card's power and its limit).
pub fn alias_sources(readings: &[SensorReading]) -> Vec<(String, Vec<String>)> {
    let s = fill(readings, &mut GpuPin::default());
    DEFS.iter()
        .enumerate()
        .filter(|(i, _)| s.slots[*i].get().is_some())
        .map(|(i, d)| {
            let ids = s.from[i].iter().filter_map(|&k| readings.get(k)).map(|r| r.id.clone()).collect();
            (d.name.to_string(), ids)
        })
        .collect()
}

fn fill(readings: &[SensorReading], pin: &mut GpuPin) -> Slots {
    let mut primary = Primary::find(readings);
    pin.apply(&mut primary, readings);
    let mut s = Slots::new();
    for (at, r) in readings.iter().enumerate() {
        if !r.value.is_finite() {
            continue;
        }
        s.at = at;
        let id = r.id.as_str();
        if let Some(rest) = id.strip_prefix("system/") {
            system(rest, r, &mut s);
        } else if let Some((card, rest)) = crate::nvml::nvml_card_of(id) {
            if primary.nvml == Some(card) {
                nvml(rest, r, &mut s);
            }
        } else if let Some(rest) = id.strip_prefix("d3dkmt/") {
            d3dkmt(rest, r, &primary, &mut s);
        } else if let Some(rest) = id.strip_prefix("adl/") {
            adl(rest, r, &primary, &mut s);
        } else if let Some(rest) = id.strip_prefix("powercap/") {
            // Package zones (`intel-rapl:0`), not their sub-zones (`intel-rapl:0:0`).
            if rest
                .split('/')
                .next()
                .is_some_and(|zone| zone.matches(':').count() == 1)
            {
                s.offer(A::CpuPower, NATIVE, Agg::Sum, r.value);
            }
        } else if let Some(rest) = id.strip_prefix("wireview/") {
            wireview(rest, r, &primary, &mut s);
        } else if let Some(rest) = id.strip_prefix("asus_power/") {
            asus_power(rest, r, &primary, &mut s);
        } else if let Some(rest) = id.strip_prefix("pawnio/cpu/") {
            pawnio_cpu(rest, r, &mut s);
        } else if id.starts_with("drive/") {
            match id.rsplit('/').next() {
                Some("temp") => s.offer(A::DiskTemp, NATIVE, Agg::MaxOfAll, r.value),
                Some("read") => s.offer(A::DiskRead, NATIVE, Agg::Sum, r.value),
                Some("write") => s.offer(A::DiskWrite, NATIVE, Agg::Sum, r.value),
                Some("warning") => {
                    let bad = !crate::drive_warnings(r.value).is_empty();
                    s.offer(A::DiskFault, NATIVE, Agg::MaxOfAll, if bad { 1.0 } else { 0.0 });
                }
                _ => {}
            }
        } else if id.starts_with("volume/") {
            if id.ends_with("/used") {
                s.offer(A::DiskUsed, NATIVE, Agg::MaxOfAll, r.value);
            }
        } else if id.starts_with("net/") {
            match id.rsplit('/').next() {
                Some("down") => s.offer(A::NetDown, NATIVE, Agg::Sum, r.value),
                Some("up") => s.offer(A::NetUp, NATIVE, Agg::Sum, r.value),
                _ => {}
            }
        } else if id.starts_with("hwmon/") {
            hwmon(r, &primary, &mut s);
        } else if id.starts_with("hwinfo/") {
            hwinfo(r, &primary, &mut s);
        } else if let Some(rest) = id.strip_prefix("lhm/") {
            lhm(rest, r, &primary, &mut s);
        }
    }
    // Each drive by its own limit.
    for d in crate::drive_temps(readings) {
        if let Some(at) = readings.iter().position(|r| std::ptr::eq(r, d.reading)) {
            s.at = at;
            s.offer(A::DiskTempLoad, NATIVE, Agg::MaxOfAll, d.reading.value / d.limit * 100.0);
        }
    }
    derive(&mut s);
    s
}

/// The system's average processor clock: first on Linux (cpufreq's), but on Windows
/// below HWiNFO's and LibreHardwareMonitor's, which see the boost; Windows' own counters
/// may not everywhere.
const fn system_clock_rank(windows: bool) -> u8 {
    if windows { LAST_RESORT } else { NATIVE }
}

fn system(rest: &str, r: &SensorReading, s: &mut Slots) {
    match rest {
        "cpu/load" => s.first(A::CpuLoad, NATIVE, r.value),
        "cpu/clock" => s.first(A::CpuClock, system_clock_rank(cfg!(windows)), r.value),
        "mem/load" => s.first(A::MemLoad, NATIVE, r.value),
        _ => {}
    }
}

fn nvml(rest: &str, r: &SensorReading, s: &mut Slots) {
    match rest {
        "temp" => s.first(A::GpuTemp, NATIVE, r.value),
        "load" => s.first(A::GpuLoad, NATIVE, r.value),
        "power" => s.first(A::GpuPower, NATIVE, r.value),
        "power_limit" => s.first(A::GpuPowerLimit, NATIVE, r.value),
        "clock_graphics" => s.first(A::GpuClock, NATIVE, r.value),
        "vram_load" => s.first(A::GpuVramLoad, NATIVE, r.value),
        "vram_temp" => s.first(A::GpuVramTemp, NATIVE, r.value),
        "hotspot" => s.first(A::GpuHotspot, NATIVE, r.value),
        fan if fan.starts_with("fan") && !fan.ends_with("_rpm") => {
            s.offer(A::GpuFan, NATIVE, Agg::Avg, r.value)
        }
        _ => {}
    }
}

/// Windows' GPU counters (AMD, Intel and other non-NVIDIA cards), one card: below
/// NVML, above the other programs.
fn d3dkmt(rest: &str, r: &SensorReading, p: &Primary<'_>, s: &mut Slots) {
    let Some((key, attr)) = rest.split_once('/') else {
        return;
    };
    if p.d3dkmt != Some(key) {
        return;
    }
    match attr {
        "temp" => s.first(A::GpuTemp, NATIVE_ALT, r.value),
        "clock_graphics" => s.first(A::GpuClock, NATIVE_ALT, r.value),
        "power_load" => s.first(A::GpuPowerLoad, NATIVE_ALT, r.value),
        "vram_total" => s.first(A::GpuVramTotal, NATIVE_ALT, r.value),
        _ => {}
    }
}

/// AMD's ADL on Windows: the hot spot and memory temperatures, load, power, fan
/// and VRAM in use of one AMD card, at the GPU counters' priority (below NVML,
/// above the other programs). Left out while NVML reads an NVIDIA card, so these
/// are never another card's than `gpu.temp`.
fn adl(rest: &str, r: &SensorReading, p: &Primary<'_>, s: &mut Slots) {
    let Some((key, attr)) = rest.split_once('/') else {
        return;
    };
    if p.nvml_held || p.adl != Some(key) {
        return;
    }
    match attr {
        "hotspot" => s.first(A::GpuHotspot, NATIVE_ALT, r.value),
        "vram_temp" => s.first(A::GpuVramTemp, NATIVE_ALT, r.value),
        "load" => s.first(A::GpuLoad, NATIVE_ALT, r.value),
        "board_power" => s.first(A::GpuPower, NATIVE_ALT, r.value),
        "power" => s.first(A::GpuPower, NATIVE_LAST, r.value),
        "fan" => s.first(A::GpuFan, NATIVE_ALT, r.value),
        // With the GPU counters' `vram_total` of the same card (both in GB).
        "vram_used" if p.d3dkmt == Some(key) => s.first(A::GpuVramUsed, NATIVE_ALT, r.value),
        _ => {}
    }
}

/// Readings of the PawnIO CPU source, named like k10temp's and coretemp's.
fn pawnio_cpu(rest: &str, r: &SensorReading, s: &mut Slots) {
    match rest {
        // Tdie only exists where Tctl runs ahead of the die temperature.
        "tdie" | "package" => s.first(A::CpuTemp, NATIVE, r.value),
        "tctl" => s.first(A::CpuTemp, NATIVE_ALT, r.value),
        // The CCDs (`tccd1`...) are readings of their own, not `cpu.temp`.
        _ => {}
    }
}

/// Readings of the WireView serial source, or of wireviewd's hwmon chip (`attr`
/// then names the hwmon attribute).
fn wireview(rest: &str, r: &SensorReading, p: &Primary<'_>, s: &mut Slots) {
    let Some((serial, what)) = rest.split_once('/') else {
        return;
    };
    if p.wireview != Some(serial) {
        return;
    }
    match what {
        "power" => s.first(A::WvPower, NATIVE, r.value),
        "current" => s.first(A::WvCurrent, NATIVE, r.value),
        "voltage" => s.first(A::WvVoltage, NATIVE, r.value),
        "fault_status" => s.first(A::WvFault, NATIVE, if r.value != 0.0 { 1.0 } else { 0.0 }),
        t if t.starts_with("temp_") => s.offer(A::WvTemp, NATIVE, Agg::Max, r.value),
        pin if pin.starts_with("pin") && pin.ends_with("_current") => {
            s.offer(A::WvCurrentMax, NATIVE, Agg::Max, r.value);
            s.offer(A::WvPinAvg, NATIVE, Agg::Avg, r.value);
        }
        _ => {}
    }
}

/// ASUS Power Detector+, the first card.
fn asus_power(rest: &str, r: &SensorReading, p: &Primary<'_>, s: &mut Slots) {
    let Some((key, what)) = rest.split_once('/') else {
        return;
    };
    if p.asus_power != Some(key) {
        return;
    }
    match what {
        "current_max" => s.first(A::GpuPinCurrentMax, NATIVE, r.value),
        "pins_idle" => s.first(A::GpuPinsIdle, NATIVE, r.value),
        "power" => s.first(A::GpuConnectorPower, NATIVE, r.value),
        _ => {}
    }
}

fn hwmon(r: &SensorReading, p: &Primary<'_>, s: &mut Slots) {
    let Some((key, chip, attr)) = hwmon_parts(&r.id) else {
        return;
    };
    let label = r.label.as_str();
    let kind = r.kind;
    match chip {
        "k10temp" | "zenpower" if kind == SensorKind::Temperature => match label {
            // Older Ryzens report Tctl with an offset; Tdie is the real value.
            "Tdie" => s.first(A::CpuTemp, HWMON, r.value),
            "Tctl" => s.first(A::CpuTemp, HWMON_ALT, r.value),
            _ => {}
        },
        "zenpower" if kind == SensorKind::Power => {
            if label == "SVI2_P_Core" || label == "SVI2_P_SoC" {
                s.offer(A::CpuPower, HWMON, Agg::Sum, r.value);
            }
        }
        "coretemp" if kind == SensorKind::Temperature => {
            if label.starts_with("Package id") {
                s.offer(A::CpuTemp, HWMON, Agg::Max, r.value);
            } else if label.starts_with("Core ") {
                s.offer(A::CpuTemp, HWMON_ALT, Agg::Max, r.value);
            }
        }
        "amdgpu" if !p.amdgpu_off => {
            let prio = if p.amdgpu == Some(key) {
                HWMON
            } else {
                HWMON_ALT
            };
            match (attr, kind) {
                (_, SensorKind::Temperature) => match label {
                    "Edge" => s.first(A::GpuTemp, prio, r.value),
                    "Junction (hot spot)" => s.first(A::GpuHotspot, prio, r.value),
                    "Memory" => s.first(A::GpuVramTemp, prio, r.value),
                    _ => {}
                },
                ("power1", _) => s.first(A::GpuPower, prio, r.value),
                ("power1_cap", _) => s.first(A::GpuPowerLimit, prio, r.value),
                ("gpu_busy", _) => s.first(A::GpuLoad, prio, r.value),
                ("vram_used", _) => s.first(A::GpuVramUsed, prio, r.value),
                ("vram_total", _) => s.first(A::GpuVramTotal, prio, r.value),
                ("pwm1", _) => s.first(A::GpuFan, prio, r.value),
                ("freq1", _) => s.first(A::GpuClock, prio, r.value),
                _ => {}
            }
        }
        "nouveau" => match attr {
            "temp1" => s.first(A::GpuTemp, HWMON_ALT, r.value),
            "power1" => s.first(A::GpuPower, HWMON_ALT, r.value),
            "pwm1" => s.first(A::GpuFan, HWMON_ALT, r.value),
            _ => {}
        },
        // A drive's first sensor is its overall temperature.
        "nvme" | "drivetemp" if attr == "temp1" => s.offer(A::DiskTemp, HWMON, Agg::MaxOfAll, r.value),
        c if c.starts_with("wireview") && p.wireview_hwmon == Some(key) => match attr {
            "power1" => s.first(A::WvPower, HWMON, r.value),
            "curr7" => s.first(A::WvCurrent, HWMON, r.value),
            "in6" => s.first(A::WvVoltage, HWMON, r.value),
            "curr1" | "curr2" | "curr3" | "curr4" | "curr5" | "curr6" => {
                s.offer(A::WvCurrentMax, HWMON, Agg::Max, r.value);
                s.offer(A::WvPinAvg, HWMON, Agg::Avg, r.value);
            }
            t if t.starts_with("temp") => s.offer(A::WvTemp, HWMON, Agg::Max, r.value),
            _ => {}
        },
        _ => {}
    }
}

/// `haystack.to_lowercase().contains(needle)` for an ASCII `needle`, without allocating.
fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

fn hwinfo(r: &SensorReading, p: &Primary<'_>, s: &mut Slots) {
    let hw = r.hardware.as_str();
    let label = r.label.as_str();
    let v = r.value;
    use SensorKind as K;
    if hw.starts_with("CPU [#0]") {
        match (r.kind, label) {
            (K::Temperature, "CPU (Tctl/Tdie)" | "CPU Package") => s.first(A::CpuTemp, HWINFO, v),
            (K::Temperature, "CPU (Tctl)" | "CPU Tctl" | "CPU (Tdie)") => {
                s.first(A::CpuTemp, HWINFO_ALT, v)
            }
            (K::Power, "CPU Package Power") => s.first(A::CpuPower, HWINFO, v),
            (K::Load, "Total CPU Usage") => s.first(A::CpuLoad, HWINFO, v),
            (K::Clock, "Core Clocks (avg)") => s.first(A::CpuClock, HWINFO, v),
            _ => {}
        }
    } else if crate::gpu_name::hwinfo_gpu(hw).is_some_and(|(n, _)| Some(n) == p.hwinfo_gpu) {
        match (r.kind, label) {
            (K::Temperature, "GPU Temperature") => s.first(A::GpuTemp, HWINFO, v),
            (K::Temperature, "GPU Hot Spot Temperature") => s.first(A::GpuHotspot, HWINFO, v),
            (K::Temperature, "GPU Memory Junction Temperature") => {
                s.first(A::GpuVramTemp, HWINFO, v)
            }
            (K::Load, "GPU Core Load") => s.first(A::GpuLoad, HWINFO, v),
            (K::Load, "GPU Memory Usage") => s.first(A::GpuVramLoad, HWINFO, v),
            (K::Load, l) if l.starts_with("GPU Fan") => s.offer(A::GpuFan, HWINFO, Agg::Avg, v),
            (K::Power, "GPU Power" | "Total Board Power" | "Total Board Power (TBP)") => {
                s.first(A::GpuPower, HWINFO, v)
            }
            (K::Clock, "GPU Clock") => s.first(A::GpuClock, HWINFO, v),
            _ => {}
        }
    } else if contains_ignore_case(hw, "wireview") {
        match r.kind {
            K::Power if label.contains("Total") || label == "Power" => {
                s.first(A::WvPower, HWINFO, v)
            }
            K::Current if label.contains("Pin") => {
                s.offer(A::WvCurrentMax, HWINFO, Agg::Max, v);
                s.offer(A::WvPinAvg, HWINFO, Agg::Avg, v);
            }
            K::Current if label.contains("Total") => s.first(A::WvCurrent, HWINFO, v),
            K::Voltage if label.contains("Average") || label.contains("Avg") => {
                s.first(A::WvVoltage, HWINFO, v)
            }
            K::Temperature => s.offer(A::WvTemp, HWINFO, Agg::Max, v),
            _ => {}
        }
    } else if r.kind == K::Temperature && label == "Drive Temperature" {
        s.offer(A::DiskTemp, HWINFO, Agg::MaxOfAll, v);
    } else if r.kind == K::Load && label == "Physical Memory Load" {
        s.first(A::MemLoad, HWINFO, v);
    }
}

fn lhm(rest: &str, r: &SensorReading, p: &Primary<'_>, s: &mut Slots) {
    let label = r.label.as_str();
    let v = r.value;
    let mut parts = rest.split('/');
    let Some(hw) = parts.next() else {
        return;
    };
    // Memory has no index: `/ram/load/0`.
    if hw == "ram" {
        if parts.next() == Some("load") && label == "Memory" {
            s.first(A::MemLoad, LHM, v);
        }
        return;
    }
    let (Some(index), Some(kind)) = (parts.next(), parts.next()) else {
        return;
    };
    match hw {
        "amdcpu" | "intelcpu" if index == "0" => match (kind, label) {
            ("temperature", "Core (Tctl/Tdie)" | "CPU Package") => s.first(A::CpuTemp, LHM, v),
            ("temperature", "Core (Tctl)" | "Core (Tdie)") => s.first(A::CpuTemp, LHM_ALT, v),
            ("load", "CPU Total") => s.first(A::CpuLoad, LHM, v),
            ("power", "Package" | "CPU Package") => s.first(A::CpuPower, LHM, v),
            ("clock", "Cores (Average)") => s.first(A::CpuClock, LHM, v),
            ("clock", l) if l.starts_with("Core #") || l.starts_with("CPU Core #") => {
                s.offer(A::CpuClock, LHM_ALT, Agg::Avg, v)
            }
            _ => {}
        },
        gpu if gpu.starts_with("gpu-") => {
            let this = &rest[..gpu.len() + 1 + index.len()];
            if p.lhm_gpu != Some(this) {
                return;
            }
            match (kind, label) {
                ("temperature", "GPU Core") => s.first(A::GpuTemp, LHM, v),
                ("temperature", "GPU Hot Spot") => s.first(A::GpuHotspot, LHM, v),
                ("temperature", "GPU Memory Junction") => s.first(A::GpuVramTemp, LHM, v),
                ("load", "GPU Core") => s.first(A::GpuLoad, LHM, v),
                ("load", "GPU Memory") => s.first(A::GpuVramLoad, LHM, v),
                ("power", "GPU Package") => s.first(A::GpuPower, LHM, v),
                ("power", "GPU Power") => s.first(A::GpuPower, LHM_ALT, v),
                ("clock", "GPU Core") => s.first(A::GpuClock, LHM, v),
                ("control", l) if l.starts_with("GPU Fan") => s.offer(A::GpuFan, LHM, Agg::Avg, v),
                _ => {}
            }
        }
        "nvme" | "ssd" | "hdd" if kind == "temperature" && matches!(label, "Temperature" | "Composite Temperature") => {
            s.offer(A::DiskTemp, LHM, Agg::MaxOfAll, v);
        }
        _ => {}
    }
}

/// Values computed from other slots.
fn derive(s: &mut Slots) {
    let (power, limit) = (*s.get(A::GpuPower), *s.get(A::GpuPowerLimit));
    if let (Some(p), Some(l)) = (power.get(), limit.get())
        && power.prio == limit.prio
        && l > 0.0
    {
        s.derived(A::GpuPowerLoad, power.prio, p * 100.0 / l, [A::GpuPower, A::GpuPowerLimit]);
    }
    let (used, total) = (*s.get(A::GpuVramUsed), *s.get(A::GpuVramTotal));
    if let (Some(u), Some(t)) = (used.get(), total.get())
        && used.prio == total.prio
        && t > 0.0
    {
        s.derived(A::GpuVramLoad, used.prio, u * 100.0 / t, [A::GpuVramUsed, A::GpuVramTotal]);
    }
    let (max, avg) = (*s.get(A::WvCurrentMax), *s.get(A::WvPinAvg));
    if let (Some(m), Some(a)) = (max.get(), avg.get())
        && max.prio == avg.prio
    {
        // Below half an ampere per pin the ratio is noise.
        let imbalance = if a >= 0.5 { (m / a - 1.0) * 100.0 } else { 0.0 };
        s.derived(A::WvImbalance, max.prio, imbalance, [A::WvCurrentMax, A::WvPinAvg]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(id: &str, hardware: &str, kind: SensorKind, label: &str, value: f64) -> SensorReading {
        SensorReading::new(id, hardware, kind, label, value)
    }

    fn get(out: &[(String, f32)], name: &str) -> Option<f32> {
        out.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
    }

    /// Each friendly signal says the readings it comes from: the one taken, the
    /// highest of a maximum, all of an average, both of a derived one.
    #[test]
    fn sources_of_the_friendly_signals() {
        use SensorKind as K;
        let readings = vec![
            r("system/cpu/load", "AMD Ryzen 9 7950X3D", K::Load, "CPU total", 12.0),
            r("hwmon/k10temp-pci-00c3/temp1", "AMD Ryzen 9 7950X3D", K::Temperature, "Tctl", 55.0),
            r("nvml/pci-1-0-0/temp", "NVIDIA GeForce RTX 5090", K::Temperature, "GPU core", 60.0),
            r("nvml/pci-1-0-0/power", "NVIDIA GeForce RTX 5090", K::Power, "Board power", 400.0),
            r("nvml/pci-1-0-0/power_limit", "NVIDIA GeForce RTX 5090", K::Power, "Power limit", 600.0),
            r("nvml/pci-1-0-0/fan1", "NVIDIA GeForce RTX 5090", K::Load, "Fan 1 speed", 30.0),
            r("nvml/pci-1-0-0/fan2", "NVIDIA GeForce RTX 5090", K::Load, "Fan 2 speed", 40.0),
            r("wireview/S1/pin1_current", "WireView Pro II", K::Current, "Pin 1", 6.0),
            r("wireview/S1/pin2_current", "WireView Pro II", K::Current, "Pin 2", 7.5),
            r("wireview/S1/pin3_current", "WireView Pro II", K::Current, "Pin 3", 6.5),
            // The second card's readings give no friendly signal.
            r("nvml/pci-2-0-0/temp", "NVIDIA GeForce RTX 3090", K::Temperature, "GPU core", 40.0),
        ];
        let src = alias_sources(&readings);
        let of = |name: &str| src.iter().find(|(n, _)| n == name).map(|(_, ids)| ids.clone()).unwrap_or_default();
        assert_eq!(of("cpu.temp"), ["hwmon/k10temp-pci-00c3/temp1"]);
        assert_eq!(of("cpu.load"), ["system/cpu/load"]);
        assert_eq!(of("gpu.temp"), ["nvml/pci-1-0-0/temp"]);
        assert_eq!(of("gpu.power_load"), ["nvml/pci-1-0-0/power", "nvml/pci-1-0-0/power_limit"]);
        assert_eq!(of("gpu.fan"), ["nvml/pci-1-0-0/fan1", "nvml/pci-1-0-0/fan2"]);
        assert_eq!(of("wireview.current_max"), ["wireview/S1/pin2_current"]);
        assert_eq!(of("wireview.imbalance").len(), 4, "the highest pin and the three of the average");
        // Only signals with a value, the same as `aliases` gives.
        let names: Vec<String> = aliases(&readings).into_iter().map(|(n, _)| n).collect();
        assert_eq!(src.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>(), names);
    }

    /// AMD's hot spot and memory temperatures from ADL beat HWiNFO and LHM, come
    /// from the GPU counters' card, and step aside while NVML reads an NVIDIA card.
    #[test]
    fn adl_temperatures_of_the_primary_amd_card() {
        let t = SensorKind::Temperature;
        let mut readings = vec![
            r("hwinfo/e0002000-0/2000001", "AMD Radeon RX 7900 XTX", t, "GPU Hot Spot Temperature", 90.0),
            r("lhm/gpu-amd/0/temperature/2", "AMD Radeon RX 7900 XTX", t, "GPU Hot Spot", 91.0),
            r("adl/pci-0-2-0/hotspot", "AMD Radeon(TM) Graphics", t, "GPU hot spot", 50.0),
            r("adl/pci-3-0-0/hotspot", "AMD Radeon RX 7900 XTX", t, "GPU hot spot", 77.0),
            r("adl/pci-3-0-0/vram_temp", "AMD Radeon RX 7900 XTX", t, "GPU memory", 70.0),
            r("d3dkmt/pci-3-0-0/vram_total", "AMD Radeon RX 7900 XTX", SensorKind::Data, "VRAM", 24.0),
            r("d3dkmt/pci-0-2-0/vram_total", "AMD Radeon(TM) Graphics", SensorKind::Data, "VRAM", 0.5),
        ];
        let out = aliases(&readings);
        assert_eq!(get(&out, "gpu.hotspot"), Some(77.0), "the discrete card, over HWiNFO and LHM");
        assert_eq!(get(&out, "gpu.vram_temp"), Some(70.0));

        // Without the GPU counters, the graphics card ADL lists, not the
        // processor's integrated GPU.
        let only_adl: Vec<_> = readings.iter().filter(|x| !x.id.starts_with("d3dkmt/")).cloned().collect();
        assert_eq!(get(&aliases(&only_adl), "gpu.hotspot"), Some(77.0));

        // With an NVIDIA card in NVML, gpu.temp is that card's: the hot spot comes
        // from the other programs, never from ADL's AMD card.
        readings.push(r("nvml/pci-1-0-0/temp", "NVIDIA GeForce RTX 5090", t, "GPU core", 64.0));
        let out = aliases(&readings);
        assert_eq!(get(&out, "gpu.hotspot"), Some(91.0));
        assert_eq!(get(&out, "gpu.vram_temp"), None);
        readings.push(r("nvml/pci-1-0-0/vram_temp", "NVIDIA H100", t, "Memory", 81.0));
        assert_eq!(get(&aliases(&readings), "gpu.vram_temp"), Some(81.0));
    }

    /// The owner's PC: a Ryzen 9 7950X's integrated Radeon (PCI bus 0x15 = 21,
    /// which sorts before bus 3 as text) and an RX 7900 XTX (bus 3), both in
    /// Windows' GPU counters and ADL, and HWiNFO listing the integrated GPU first.
    /// Every GPU signal is the 7900 XTX's.
    fn igpu_and_rdna3() -> Vec<SensorReading> {
        use candela_smbus::adl::PmLog;
        let mut readings = crate::d3dkmt::map_adapter(
            "pci-21-0-0",
            &crate::gpu_name::display_name("AMD Radeon(TM) Graphics"),
            512 << 20,
            &crate::d3dkmt::Sample {
                temperature_dc: 480,
                core_hz: 2_200_000_000,
                memory_hz: 3_000_000_000,
                ..Default::default()
            },
        );
        readings.extend(crate::d3dkmt::map_adapter(
            "pci-3-0-0",
            "AMD Radeon RX 7900 XTX",
            24 << 30,
            &crate::d3dkmt::Sample {
                temperature_dc: 630,
                fan_rpm: 1712,
                has_fan: true,
                power_permille: 965,
                memory_hz: 1_249_000_000,
                core_hz: 2_498_000_000,
            },
        ));
        readings.extend(crate::adl::map_card(
            "pci-21-0-0",
            "AMD Radeon(TM) Graphics",
            &PmLog {
                edge_c: Some(48.0),
                gfx_load_pct: Some(4.0),
                asic_power_w: Some(9.0),
                ..PmLog::default()
            },
            Some(310),
        ));
        readings.extend(crate::adl::map_card(
            "pci-3-0-0",
            "AMD Radeon RX 7900 XTX",
            &PmLog {
                edge_c: Some(63.0),
                hotspot_c: Some(86.0),
                vram_c: Some(74.0),
                mcd_hotspot_c: Some(71.0),
                fan_rpm: Some(1712.0),
                fan_pct: Some(41.0),
                gfx_load_pct: Some(97.0),
                mem_load_pct: Some(58.0),
                gfx_mv: Some(1063.0),
                asic_power_w: Some(338.0),
                ..PmLog::default()
            },
            Some(6 * 1024),
        ));
        let t = SensorKind::Temperature;
        readings.extend([
            r("hwinfo/e0002000-0/1000000", "GPU [#0]: AMD Radeon(TM) Graphics", t, "GPU Temperature", 48.0),
            r("hwinfo/e0002000-0/7000000", "GPU [#0]: AMD Radeon(TM) Graphics", SensorKind::Load, "GPU Core Load", 4.0),
            r("hwinfo/e0002001-0/1000000", "GPU [#1]: AMD Radeon RX 7900 XTX", t, "GPU Temperature", 63.0),
            r("hwinfo/e0002001-0/7000000", "GPU [#1]: AMD Radeon RX 7900 XTX", SensorKind::Load, "GPU Core Load", 96.0),
        ]);
        readings
    }

    #[test]
    fn an_integrated_radeon_never_gives_the_gpu_signals() {
        let readings = igpu_and_rdna3();
        assert_eq!(primary_windows_gpu(&readings), Some("pci-3-0-0"));
        assert_eq!(primary_hwinfo_gpu(&readings), Some(1));
        let out = aliases(&readings);
        assert_eq!(get(&out, "gpu.temp"), Some(63.0));
        assert_eq!(get(&out, "gpu.hotspot"), Some(86.0));
        assert_eq!(get(&out, "gpu.vram_temp"), Some(74.0));
        assert_eq!(get(&out, "gpu.load"), Some(97.0), "ADL's, over HWiNFO's");
        assert_eq!(get(&out, "gpu.power"), Some(338.0), "the chip's power without the board's");
        assert_eq!(get(&out, "gpu.power_load"), Some(96.5));
        assert_eq!(get(&out, "gpu.clock"), Some(2498.0));
        assert_eq!(get(&out, "gpu.fan"), Some(41.0));
        assert_eq!(get(&out, "gpu.vram_load"), Some(25.0), "6 of 24 GB");

        // The board's power wins where the driver reports it.
        let mut with_board = readings.clone();
        with_board.push(r("adl/pci-3-0-0/board_power", "AMD Radeon RX 7900 XTX", SensorKind::Power, "Board power", 355.0));
        assert_eq!(get(&aliases(&with_board), "gpu.power"), Some(355.0));

        // Even when the integrated GPU's UMA buffer is set larger than the card's
        // memory, the card counts.
        let mut big_uma = readings.clone();
        for x in &mut big_uma {
            if x.id == "d3dkmt/pci-21-0-0/vram_total" {
                x.value = 32.0;
            }
        }
        assert_eq!(primary_windows_gpu(&big_uma), Some("pci-3-0-0"));

        // Only HWiNFO: its graphics card, not its GPU [#0].
        let only_hwinfo: Vec<_> = readings.iter().filter(|x| x.id.starts_with("hwinfo/")).cloned().collect();
        let out = aliases(&only_hwinfo);
        assert_eq!((get(&out, "gpu.temp"), get(&out, "gpu.load")), (Some(63.0), Some(96.0)));

        // The two GPUs have names that can't be mixed up, the same in both sources.
        let names = |key: &str| {
            let mut n: Vec<&str> = readings
                .iter()
                .filter(|x| x.id.split('/').nth(1) == Some(key))
                .map(|x| x.hardware.as_str())
                .collect();
            n.dedup();
            n
        };
        assert_eq!(names("pci-21-0-0"), ["AMD Radeon(TM) Graphics (integrated)"]);
        assert_eq!(names("pci-3-0-0"), ["AMD Radeon RX 7900 XTX"]);
    }

    /// While the card the GPU signals came from is gone (its driver restarting), the
    /// integrated chip doesn't answer for it: no value, until the card is back.
    #[test]
    fn a_card_gone_for_a_while_leaves_the_gpu_signals_empty() {
        let full = igpu_and_rdna3();
        let igpu_only: Vec<_> = full
            .iter()
            .filter(|x| !x.id.contains("pci-3-0-0") && !x.hardware.starts_with("GPU [#1]"))
            .cloned()
            .collect();
        assert_eq!(get(&aliases(&igpu_only), "gpu.temp"), Some(48.0), "a fresh look takes the chip");
        let mut pin = GpuPin::default();
        assert_eq!(get(&aliases_held(&full, &mut pin), "gpu.temp"), Some(63.0));
        let gone = aliases_held(&igpu_only, &mut pin);
        assert!(gone.iter().all(|(n, _)| !n.starts_with("gpu.")), "{gone:?}");
        let back = aliases_held(&full, &mut pin);
        assert_eq!((get(&back, "gpu.temp"), get(&back, "gpu.hotspot")), (Some(63.0), Some(86.0)));
        // The same readings again and again give the same values.
        for _ in 0..3 {
            assert_eq!(aliases_held(&full, &mut pin), back);
        }

        // A card whose driver loads late takes over from the chip.
        let mut pin = GpuPin::default();
        assert_eq!(get(&aliases_held(&igpu_only, &mut pin), "gpu.temp"), Some(48.0));
        assert_eq!(get(&aliases_held(&full, &mut pin), "gpu.temp"), Some(63.0));
        assert_eq!(get(&aliases_held(&igpu_only, &mut pin), "gpu.temp"), None);
    }

    /// Linux: while NVML has lost the NVIDIA card, the processor's Radeon doesn't
    /// give `gpu.temp`.
    #[test]
    fn an_nvidia_card_gone_isnt_replaced_by_the_amd_chip() {
        let t = SensorKind::Temperature;
        let igpu = r("hwmon/amdgpu-pci-1000/temp1", "AMD Raphael", t, "Edge", 45.0);
        let card = r("nvml/pci-9-0-0/temp", "NVIDIA GeForce RTX 5090", t, "GPU core", 64.0);
        let mut pin = GpuPin::default();
        assert_eq!(get(&aliases_held(&[igpu.clone(), card.clone()], &mut pin), "gpu.temp"), Some(64.0));
        assert_eq!(get(&aliases_held(std::slice::from_ref(&igpu), &mut pin), "gpu.temp"), None);
        assert_eq!(get(&aliases_held(&[igpu, card], &mut pin), "gpu.temp"), Some(64.0));
    }

    #[test]
    fn pci_keys_sort_by_number() {
        assert!(pci_order("pci-3-0-0") < pci_order("pci-21-0-0"));
        assert!(pci_order("pci-21-0-0") < pci_order("1002-164e-0"));
    }

    /// LHM: a graphics card over the processor's GPU, whatever their numbers.
    #[test]
    fn lhm_prefers_the_graphics_card() {
        let t = SensorKind::Temperature;
        let readings = vec![
            r("lhm/gpu-amd/0/temperature/0", "AMD Radeon(TM) Graphics", t, "GPU Core", 45.0),
            r("lhm/gpu-amd/1/temperature/0", "AMD Radeon RX 7900 XTX", t, "GPU Core", 62.0),
        ];
        assert_eq!(get(&aliases(&readings), "gpu.temp"), Some(62.0));
    }

    /// ASUS Power Detector+: the first card's busiest pin and connector power, and
    /// NVAPI's hot spot through the NVML source.
    #[test]
    fn power_detector_and_nvapi_hot_spot() {
        use SensorKind as K;
        let hw = "ROG Astral RTX 5090 OC Power Detector+";
        let readings = vec![
            r("asus_power/pci-1-0-0/current_max", hw, K::Current, "Highest pin current", 8.6),
            r("asus_power/pci-1-0-0/pins_idle", hw, K::Other, "Pins without current", 1.0),
            r("asus_power/pci-1-0-0/power", hw, K::Power, "Connector power", 580.0),
            r("asus_power/pci-1-0-0/pin3_current", hw, K::Current, "Pin 3 current", 8.6),
            // A second card sorts after the first: ignored.
            r("asus_power/pci-2-0-0/current_max", hw, K::Current, "Highest pin current", 9.9),
            r("nvml/gpu0/hotspot", "NVIDIA GeForce RTX 4090", K::Temperature, "GPU hot spot", 71.0),
            r("hwinfo/f0000300-0/1", "GPU [#0]: NVIDIA GeForce RTX 4090", K::Temperature, "GPU Hot Spot Temperature", 73.0),
        ];
        let out = aliases(&readings);
        assert_eq!(get(&out, "gpu.pin_current_max"), Some(8.6));
        assert_eq!(get(&out, "gpu.pins_idle"), Some(1.0));
        assert_eq!(get(&out, "gpu.connector_power"), Some(580.0));
        assert_eq!(get(&out, "gpu.hotspot"), Some(71.0), "Candela's own read beats HWiNFO");
        assert_eq!(get(&aliases(&[]), "gpu.pin_current_max"), None);
    }

    /// The hottest drive, the one closest to its own limit, bad health and the
    /// fullest volume, each with the reading it comes from.
    #[test]
    fn drives() {
        use SensorKind as K;
        let mut readings = vec![
            r("drive/a-1/temp", "A", K::Temperature, "Temperature", 60.0),
            r("drive/a-1/temp_limit", "A", K::Temperature, "Temperature limit", 80.0),
            r("drive/a-1/warning", "A", K::Other, "Health warning", 2.0),
            r("drive/b-2/temp", "B", K::Temperature, "Temperature", 55.0),
            r("drive/b-2/temp_limit", "B", K::Temperature, "Temperature limit", 60.0),
            r("drive/b-2/warning", "B", K::Other, "Health warning", 0.0),
            r("volume/c/used", "Volumes", K::Load, "C: used", 71.0),
            r("volume/c/free", "Volumes", K::Data, "C: free", 500.0),
            r("volume/d/used", "Volumes", K::Load, "D: used", 93.0),
            r("hwinfo/f0000500-0/1", "S.M.A.R.T.: C", K::Temperature, "Drive Temperature", 70.0),
        ];
        let out = aliases(&readings);
        assert_eq!(get(&out, "disk.temp"), Some(60.0), "Candela's own read beats HWiNFO");
        assert!((get(&out, "disk.temp_load").unwrap() - 91.667).abs() < 0.01);
        assert_eq!(get(&out, "disk.fault"), Some(0.0), "too hot is no bad health");
        assert_eq!(get(&out, "disk.used"), Some(93.0));
        let from = alias_sources(&readings);
        let of = |name: &str| from.iter().find(|(n, _)| n == name).unwrap().1.clone();
        assert_eq!(of("disk.temp"), ["drive/a-1/temp", "drive/b-2/temp"], "no one drive's own");
        assert_eq!(of("disk.temp_load"), ["drive/a-1/temp", "drive/b-2/temp"]);
        assert_eq!(of("disk.used"), ["volume/c/used", "volume/d/used"]);
        readings[5].value = 5.0;
        assert_eq!(get(&aliases(&readings), "disk.fault"), Some(1.0));
        // Linux: the kernel's chips, of each the overall temperature.
        let readings = [
            r("hwmon/nvme-pci-0300/temp1", "X", K::Temperature, "Composite", 45.0),
            r("hwmon/nvme-pci-0300/temp2", "X", K::Temperature, "Sensor 1", 63.0),
            r("hwmon/drivetemp-scsi-0-0-0-0/temp1", "Y", K::Temperature, "Temperature 1", 39.0),
        ];
        let out = aliases(&readings);
        assert_eq!(get(&out, "disk.temp"), Some(45.0));
        assert!((get(&out, "disk.temp_load").unwrap() - 60.0).abs() < 0.01, "39 of 65 °C");
        assert_eq!(get(&out, "disk.fault"), None);
        let lhm = [r("lhm/nvme/0/temperature/0", "X", K::Temperature, "Composite Temperature", 51.0)];
        assert_eq!(get(&aliases(&lhm), "disk.temp"), Some(51.0));
        assert_eq!(get(&aliases(&lhm), "disk.temp_load"), None, "no limit known");
    }

    /// What all drives and adapters do together, and each reading that is part of it.
    #[test]
    fn speeds_are_sums() {
        use SensorKind as K;
        let mut readings = Vec::new();
        for (id, value) in [("drive/a-1/read", 120.0), ("drive/a-1/write", 3.0), ("drive/b-2/read", 30.0), ("drive/b-2/write", 0.0), ("net/ens18/down", 94.0), ("net/ens18/up", 2.0), ("net/wlan0/down", 1.0)] {
            readings.push(r(id, "X", K::Throughput, "", value));
        }
        let out = aliases(&readings);
        let get = |n: &str| get(&out, n);
        assert_eq!((get("disk.read"), get("disk.write")), (Some(150.0), Some(3.0)));
        assert_eq!((get("net.down"), get("net.up")), (Some(95.0), Some(2.0)));
        let from = alias_sources(&readings);
        assert_eq!(from.iter().find(|(n, _)| n == "disk.read").unwrap().1, ["drive/a-1/read", "drive/b-2/read"]);
        assert_eq!(aliases(&readings[..1]).iter().filter(|(n, _)| n.starts_with("disk.")).count(), 1);
    }

    #[test]
    fn catalog_matches_the_aliases() {
        let cat = alias_catalog();
        assert_eq!(cat.len(), PUBLISHED);
        // DEFS follows the order of the enum.
        assert_eq!(DEFS[A::CpuTemp as usize].name, "cpu.temp");
        assert_eq!(DEFS[A::GpuPowerLoad as usize].name, "gpu.power_load");
        assert_eq!(DEFS[A::MemLoad as usize].name, "mem.load");
        assert_eq!(DEFS[A::WvImbalance as usize].name, "wireview.imbalance");
        assert_eq!(DEFS[A::WvFault as usize].name, "wireview.fault");
        assert_eq!(DEFS[A::GpuConnectorPower as usize].name, "gpu.connector_power");
        assert_eq!(DEFS[A::DiskUsed as usize].name, "disk.used");
        assert_eq!(DEFS[A::NetUp as usize].name, "net.up");
        assert_eq!(DEFS[A::BatteryLowest as usize].name, "battery.lowest");
        let names: Vec<&str> = cat.iter().map(|d| d.name.as_str()).collect();
        for required in [
            "cpu.temp",
            "cpu.load",
            "cpu.power",
            "cpu.clock",
            "gpu.temp",
            "gpu.hotspot",
            "gpu.load",
            "gpu.power",
            "gpu.vram_load",
            "gpu.fan",
            "mem.load",
            "wireview.power",
            "wireview.current_max",
            "wireview.temp",
        ] {
            assert!(names.contains(&required), "{required} missing");
        }
        assert!(cat.iter().all(|d| d.range[0] < d.range[1]));
    }

    #[test]
    fn on_windows_hwinfo_and_lhm_have_the_processor_clock_before_the_system() {
        use SensorKind as K;
        let system = r("system/cpu/clock", "AMD Ryzen 9 9950X", K::Clock, "Average core clock", 4300.0);
        let hwinfo = r("hwinfo/f0000300-0/4000000", "CPU [#0]: AMD Ryzen 9 9950X", K::Clock, "Core Clocks (avg)", 5400.0);
        let lhm = r("lhm/amdcpu/0/clock/0", "AMD Ryzen 9 9950X", K::Clock, "Cores (Average)", 5300.0);
        let clock = |readings: &[SensorReading]| get(&aliases(readings), "cpu.clock");
        let windows = cfg!(windows);
        assert_eq!(clock(&[system.clone(), hwinfo.clone(), lhm.clone()]), Some(if windows { 5400.0 } else { 4300.0 }));
        assert_eq!(clock(&[system.clone(), lhm]), Some(if windows { 5300.0 } else { 4300.0 }));
        assert_eq!(clock(&[system, hwinfo]), Some(if windows { 5400.0 } else { 4300.0 }));
        assert!(system_clock_rank(true) > LHM_ALT && system_clock_rank(false) < HWINFO);
    }

    #[test]
    fn linux_desktop_with_nvidia() {
        use SensorKind as K;
        let readings = vec![
            r(
                "hwmon/k10temp-pci-00c3/temp1",
                "AMD Ryzen 9 7950X3D",
                K::Temperature,
                "Tctl",
                71.0,
            ),
            r(
                "hwmon/k10temp-pci-00c3/temp3",
                "AMD Ryzen 9 7950X3D",
                K::Temperature,
                "Tccd1",
                65.0,
            ),
            r(
                "system/cpu/load",
                "AMD Ryzen 9 7950X3D",
                K::Load,
                "CPU total",
                42.0,
            ),
            r(
                "system/cpu/clock",
                "AMD Ryzen 9 7950X3D",
                K::Clock,
                "Average core clock",
                5100.0,
            ),
            r(
                "system/mem/load",
                "System memory",
                K::Load,
                "Physical memory load",
                33.0,
            ),
            r(
                "powercap/intel-rapl:0/power",
                "AMD Ryzen 9 7950X3D",
                K::Power,
                "Package power",
                120.0,
            ),
            r(
                "powercap/intel-rapl:0:0/power",
                "AMD Ryzen 9 7950X3D",
                K::Power,
                "Cores power",
                90.0,
            ),
            // The iGPU through amdgpu, the RTX through NVML: NVML wins. Of two NVIDIA
            // cards the one NVML counts first: bus 9 before bus 10.
            r(
                "hwmon/amdgpu-pci-1000/temp1",
                "AMD Raphael",
                K::Temperature,
                "Edge",
                45.0,
            ),
            r(
                "hwmon/amdgpu-pci-1000/vram_total",
                "AMD Raphael",
                K::Data,
                "VRAM total",
                0.5,
            ),
            r(
                "nvml/pci-9-0-0/temp",
                "NVIDIA GeForce RTX 5090",
                K::Temperature,
                "GPU core",
                64.0,
            ),
            r(
                "nvml/pci-9-0-0/load",
                "NVIDIA GeForce RTX 5090",
                K::Load,
                "GPU core",
                97.0,
            ),
            r(
                "nvml/pci-9-0-0/power",
                "NVIDIA GeForce RTX 5090",
                K::Power,
                "Board power",
                517.5,
            ),
            r(
                "nvml/pci-9-0-0/power_limit",
                "NVIDIA GeForce RTX 5090",
                K::Power,
                "Power limit",
                575.0,
            ),
            r(
                "nvml/pci-9-0-0/clock_graphics",
                "NVIDIA GeForce RTX 5090",
                K::Clock,
                "Core",
                2805.0,
            ),
            r(
                "nvml/pci-9-0-0/vram_load",
                "NVIDIA GeForce RTX 5090",
                K::Load,
                "VRAM",
                37.5,
            ),
            r(
                "nvml/pci-9-0-0/fan1",
                "NVIDIA GeForce RTX 5090",
                K::Load,
                "Fan 1 speed",
                50.0,
            ),
            r(
                "nvml/pci-9-0-0/fan2",
                "NVIDIA GeForce RTX 5090",
                K::Load,
                "Fan 2 speed",
                60.0,
            ),
            r(
                "nvml/pci-9-0-0/fan1_rpm",
                "NVIDIA GeForce RTX 5090",
                K::Fan,
                "Fan 1",
                1650.0,
            ),
            r(
                "nvml/pci-10-0-0/temp",
                "NVIDIA GeForce RTX 3090",
                K::Temperature,
                "GPU core",
                99.0,
            ),
        ];
        let out = aliases(&readings);
        assert_eq!(get(&out, "cpu.temp"), Some(71.0));
        assert_eq!(get(&out, "cpu.load"), Some(42.0));
        assert_eq!(get(&out, "cpu.power"), Some(120.0), "package zone only");
        assert_eq!(get(&out, "cpu.clock"), Some(5100.0));
        assert_eq!(get(&out, "mem.load"), Some(33.0));
        assert_eq!(get(&out, "gpu.temp"), Some(64.0));
        assert_eq!(get(&out, "gpu.load"), Some(97.0));
        assert_eq!(get(&out, "gpu.power"), Some(517.5));
        assert_eq!(get(&out, "gpu.power_load"), Some(90.0));
        assert_eq!(get(&out, "gpu.clock"), Some(2805.0));
        assert_eq!(get(&out, "gpu.vram_load"), Some(37.5));
        assert_eq!(get(&out, "gpu.fan"), Some(55.0));
        assert_eq!(get(&out, "gpu.hotspot"), None);
        assert_eq!(get(&out, "wireview.power"), None);
    }

    fn wireview_readings(prefix: &str, currents: [f64; 6]) -> Vec<SensorReading> {
        use SensorKind as K;
        let hw = "WireView Pro II";
        let mut v: Vec<SensorReading> = currents
            .iter()
            .enumerate()
            .map(|(i, a)| {
                r(
                    &format!("{prefix}/pin{}_current", i + 1),
                    hw,
                    K::Current,
                    "pin",
                    *a,
                )
            })
            .collect();
        v.push(r(
            &format!("{prefix}/power"),
            hw,
            K::Power,
            "Total power",
            596.3,
        ));
        v.push(r(
            &format!("{prefix}/current"),
            hw,
            K::Current,
            "Total current",
            currents.iter().sum(),
        ));
        v.push(r(
            &format!("{prefix}/voltage"),
            hw,
            K::Voltage,
            "Average voltage",
            12.05,
        ));
        v.push(r(
            &format!("{prefix}/temp_in"),
            hw,
            K::Temperature,
            "in",
            45.2,
        ));
        v.push(r(
            &format!("{prefix}/temp_out"),
            hw,
            K::Temperature,
            "out",
            48.7,
        ));
        v.push(r(
            &format!("{prefix}/fault_status"),
            hw,
            K::Other,
            "faults",
            0.0,
        ));
        v
    }

    #[test]
    fn wireview_from_the_serial_source() {
        let mut readings =
            wireview_readings("wireview/1A2B3C4D5E6F", [8.0, 8.0, 12.0, 8.0, 8.0, 4.0]);
        // A second device sorts after the first: ignored.
        readings.extend(wireview_readings("wireview/9999", [20.0; 6]));
        let out = aliases(&readings);
        assert_eq!(get(&out, "wireview.power"), Some(596.3));
        assert_eq!(get(&out, "wireview.current"), Some(48.0));
        assert_eq!(get(&out, "wireview.current_max"), Some(12.0));
        assert_eq!(get(&out, "wireview.imbalance"), Some(50.0));
        assert_eq!(get(&out, "wireview.voltage"), Some(12.05));
        assert_eq!(get(&out, "wireview.temp"), Some(48.7));
        assert_eq!(get(&out, "wireview.fault"), Some(0.0));
    }

    #[test]
    fn wireview_from_wireviewd_hwmon() {
        use SensorKind as K;
        let hw = "WireView Pro II";
        let mut readings = vec![
            r(
                "hwmon/wireview-isa-0000/power1",
                hw,
                K::Power,
                "Total power",
                300.0,
            ),
            r(
                "hwmon/wireview-isa-0000/curr7",
                hw,
                K::Current,
                "Total current",
                25.0,
            ),
            r(
                "hwmon/wireview-isa-0000/in6",
                hw,
                K::Voltage,
                "Average voltage",
                12.1,
            ),
            r(
                "hwmon/wireview-isa-0000/temp1",
                hw,
                K::Temperature,
                "in",
                40.0,
            ),
            r(
                "hwmon/wireview-isa-0000/temp2",
                hw,
                K::Temperature,
                "out",
                41.5,
            ),
            r(
                "hwmon/wireview-isa-0000/power1_cap",
                hw,
                K::Power,
                "PSU capability (sense pins)",
                600.0,
            ),
        ];
        for i in 1..=6 {
            readings.push(r(
                &format!("hwmon/wireview-isa-0000/curr{i}"),
                hw,
                K::Current,
                "pin",
                0.1,
            ));
        }
        let out = aliases(&readings);
        assert_eq!(get(&out, "wireview.power"), Some(300.0));
        assert_eq!(get(&out, "wireview.current"), Some(25.0));
        assert_eq!(get(&out, "wireview.current_max"), Some(0.1));
        assert_eq!(
            get(&out, "wireview.imbalance"),
            Some(0.0),
            "idle: no imbalance"
        );
        assert_eq!(get(&out, "wireview.voltage"), Some(12.1));
        assert_eq!(get(&out, "wireview.temp"), Some(41.5));
    }

    #[test]
    fn windows_with_lhm_and_hwinfo() {
        use SensorKind as K;
        let cpu = "CPU [#0]: AMD Ryzen 9 9950X3D: Enhanced";
        let gpu = "GPU [#0]: NVIDIA GeForce RTX 5090";
        let readings = vec![
            r(
                "lhm/amdcpu/0/temperature/2",
                "AMD Ryzen 9 9950X3D",
                K::Temperature,
                "Core (Tctl/Tdie)",
                78.4,
            ),
            r(
                "lhm/amdcpu/0/clock/1",
                "AMD Ryzen 9 9950X3D",
                K::Clock,
                "Core #1",
                5600.0,
            ),
            r(
                "lhm/amdcpu/0/clock/2",
                "AMD Ryzen 9 9950X3D",
                K::Clock,
                "Core #2",
                5400.0,
            ),
            r(
                "lhm/amdcpu/0/power/0",
                "AMD Ryzen 9 9950X3D",
                K::Power,
                "Package",
                142.6,
            ),
            r("lhm/ram/load/0", "Total Memory", K::Load, "Memory", 41.2),
            r(
                "lhm/gpu-amd/0/temperature/0",
                "AMD Radeon(TM) Graphics",
                K::Temperature,
                "GPU Core",
                50.0,
            ),
            r(
                "lhm/gpu-nvidia/0/temperature/0",
                "NVIDIA GeForce RTX 5090",
                K::Temperature,
                "GPU Core",
                64.0,
            ),
            r(
                "lhm/gpu-nvidia/0/temperature/2",
                "NVIDIA GeForce RTX 5090",
                K::Temperature,
                "GPU Hot Spot",
                76.3,
            ),
            r(
                "lhm/gpu-nvidia/0/control/1",
                "NVIDIA GeForce RTX 5090",
                K::Load,
                "GPU Fan 1",
                55.0,
            ),
            r(
                "hwinfo/f0000300-0/1000000",
                cpu,
                K::Temperature,
                "CPU (Tctl/Tdie)",
                78.0,
            ),
            r(
                "hwinfo/f0000300-0/7000000",
                cpu,
                K::Load,
                "Total CPU Usage",
                54.0,
            ),
            r(
                "hwinfo/e0000100-0/1000002",
                gpu,
                K::Temperature,
                "GPU Hot Spot Temperature",
                77.0,
            ),
            r(
                "hwinfo/e0000100-0/7000001",
                gpu,
                K::Load,
                "GPU Memory Usage",
                37.0,
            ),
        ];
        let out = aliases(&readings);
        // HWiNFO before LHM.
        assert_eq!(get(&out, "cpu.temp"), Some(78.0));
        assert_eq!(get(&out, "cpu.load"), Some(54.0));
        assert_eq!(get(&out, "gpu.hotspot"), Some(77.0));
        assert_eq!(get(&out, "gpu.vram_load"), Some(37.0));
        // Only LHM has these; its NVIDIA GPU is preferred over the iGPU.
        assert_eq!(get(&out, "gpu.temp"), Some(64.0));
        assert_eq!(get(&out, "cpu.clock"), Some(5500.0));
        assert_eq!(get(&out, "cpu.power"), Some(142.6));
        assert_eq!(get(&out, "gpu.fan"), Some(55.0));
        assert_eq!(get(&out, "mem.load"), Some(41.2));
    }

    #[test]
    fn pawnio_cpu_temperature_before_hwinfo_and_lhm() {
        use SensorKind as K;
        let hw = "AMD Ryzen 9 9950X3D";
        let pawnio = [
            r("pawnio/cpu/tctl", hw, K::Temperature, "Tctl", 66.0),
            r("pawnio/cpu/tccd1", hw, K::Temperature, "Tccd1", 74.5),
            r("pawnio/cpu/tccd2", hw, K::Temperature, "Tccd2", 59.0),
        ];
        let hwinfo = [
            r(
                "hwinfo/f0000300-0/1000000",
                "CPU [#0]: AMD Ryzen 9 9950X3D: Enhanced",
                K::Temperature,
                "CPU (Tctl/Tdie)",
                66.5,
            ),
            r(
                "hwinfo/f0000300-0/1000001",
                "CPU [#0]: AMD Ryzen 9 9950X3D: Enhanced",
                K::Temperature,
                "CPU CCD1 (Tdie)",
                74.0,
            ),
        ];
        let lhm = [r(
            "lhm/amdcpu/0/temperature/2",
            hw,
            K::Temperature,
            "Core (Tctl/Tdie)",
            67.0,
        )];
        let temp = |sets: &[&[SensorReading]]| get(&aliases(&sets.concat()), "cpu.temp");
        // PawnIO alone: Tctl, not the hottest CCD.
        assert_eq!(temp(&[&pawnio]), Some(66.0));
        // HWiNFO and LibreHardwareMonitor running as well, in any order.
        assert_eq!(temp(&[&hwinfo, &lhm, &pawnio]), Some(66.0));
        assert_eq!(temp(&[&pawnio, &lhm, &hwinfo]), Some(66.0));
        // Without PawnIO (not installed, no administrator rights): as before.
        assert_eq!(temp(&[&lhm, &hwinfo]), Some(66.5));
        assert_eq!(temp(&[&lhm]), Some(67.0));
        // Only Tctl counts, never a CCD on its own.
        assert_eq!(temp(&[&pawnio[1..]]), None);
    }

    #[test]
    fn pawnio_tdie_wins_over_tctl_and_intel_reports_the_package() {
        use SensorKind as K;
        let hw = "AMD Ryzen 7 1800X";
        let older = [
            r("pawnio/cpu/tctl", hw, K::Temperature, "Tctl", 70.0),
            r("pawnio/cpu/tdie", hw, K::Temperature, "Tdie", 50.0),
        ];
        assert_eq!(get(&aliases(&older), "cpu.temp"), Some(50.0));
        let reversed: Vec<SensorReading> = older.iter().rev().cloned().collect();
        assert_eq!(get(&aliases(&reversed), "cpu.temp"), Some(50.0));
        let intel = [
            r(
                "hwinfo/f0000001-0/1000000",
                "CPU [#0]: Intel Core i9-13900K",
                K::Temperature,
                "CPU Package",
                63.0,
            ),
            r(
                "pawnio/cpu/package",
                "13th Gen Intel Core i9-13900K",
                K::Temperature,
                "Package",
                62.0,
            ),
        ];
        assert_eq!(get(&aliases(&intel), "cpu.temp"), Some(62.0));
    }

    #[test]
    fn amd_discrete_gpu_is_preferred_over_the_igpu() {
        use SensorKind as K;
        let readings = vec![
            r(
                "hwmon/amdgpu-pci-1000/temp1",
                "AMD Raphael",
                K::Temperature,
                "Edge",
                45.0,
            ),
            r(
                "hwmon/amdgpu-pci-1000/vram_total",
                "AMD Raphael",
                K::Data,
                "VRAM total",
                0.5,
            ),
            r(
                "hwmon/amdgpu-pci-0300/temp1",
                "AMD Radeon RX 7900 XTX",
                K::Temperature,
                "Edge",
                61.0,
            ),
            r(
                "hwmon/amdgpu-pci-0300/temp2",
                "AMD Radeon RX 7900 XTX",
                K::Temperature,
                "Junction (hot spot)",
                80.0,
            ),
            r(
                "hwmon/amdgpu-pci-0300/power1",
                "AMD Radeon RX 7900 XTX",
                K::Power,
                "PPT",
                300.0,
            ),
            r(
                "hwmon/amdgpu-pci-0300/power1_cap",
                "AMD Radeon RX 7900 XTX",
                K::Power,
                "PPT limit",
                400.0,
            ),
            r(
                "hwmon/amdgpu-pci-0300/vram_used",
                "AMD Radeon RX 7900 XTX",
                K::Data,
                "VRAM used",
                6.0,
            ),
            r(
                "hwmon/amdgpu-pci-0300/vram_total",
                "AMD Radeon RX 7900 XTX",
                K::Data,
                "VRAM total",
                24.0,
            ),
            r(
                "hwmon/amdgpu-pci-0300/gpu_busy",
                "AMD Radeon RX 7900 XTX",
                K::Load,
                "GPU load",
                88.0,
            ),
        ];
        let out = aliases(&readings);
        assert_eq!(get(&out, "gpu.temp"), Some(61.0));
        assert_eq!(get(&out, "gpu.hotspot"), Some(80.0));
        assert_eq!(get(&out, "gpu.power_load"), Some(75.0));
        assert_eq!(get(&out, "gpu.vram_load"), Some(25.0));
        assert_eq!(get(&out, "gpu.load"), Some(88.0));
    }

    #[test]
    fn hwinfo_wireview_sensor() {
        use SensorKind as K;
        let hw = "Thermal Grizzly WireView Pro II";
        let readings = vec![
            r("hwinfo/a-0/1", hw, K::Power, "Total Power", 410.0),
            r("hwinfo/a-0/2", hw, K::Current, "Pin 1 Current", 6.0),
            r("hwinfo/a-0/3", hw, K::Current, "Pin 2 Current", 7.5),
            r("hwinfo/a-0/4", hw, K::Temperature, "Temperature In", 39.0),
        ];
        let out = aliases(&readings);
        assert_eq!(get(&out, "wireview.power"), Some(410.0));
        assert_eq!(get(&out, "wireview.current_max"), Some(7.5));
        assert_eq!(get(&out, "wireview.temp"), Some(39.0));
        assert!(contains_ignore_case("THERMAL GRIZZLY WIREVIEW", "wireview"));
        assert!(!contains_ignore_case("Wire", "wireview"));
    }

    #[test]
    fn no_readings_no_aliases() {
        assert!(aliases(&[]).is_empty());
        let nan = [r(
            "system/cpu/load",
            "CPU",
            SensorKind::Load,
            "CPU total",
            f64::NAN,
        )];
        assert!(aliases(&nan).is_empty());
    }
}
