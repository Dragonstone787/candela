//! NVIDIA GPUs through NVML, which comes with the driver (`nvml.dll` in System32,
//! `libnvidia-ml.so.1` on Linux).
//!
//! - Power limit, in milliwatts: `nvmlDeviceGetPowerManagementLimitConstraints`
//!   (the card's own minimum and maximum), `GetPowerManagementDefaultLimit`,
//!   `GetPowerManagementLimit` and `SetPowerManagementLimit`.
//! - Clock offsets of the highest performance state (P0, as MSI Afterburner sets
//!   them): `nvmlDeviceGetClockOffsets`/`SetClockOffsets` on newer drivers, else
//!   `Get/SetGpcClkVfOffset` and `Get/SetMemClkVfOffset` with the ranges from
//!   `GetGpcClkMinMaxVfOffset`/`GetMemClkMinMaxVfOffset`, which nvml-wrapper
//!   doesn't wrap: those two are called through the loaded library.
//! - Core clock limit (downclocking): `nvmlDeviceSetGpuLockedClocks` from the
//!   lowest clock of P0 (`GetMinMaxClockOfPState`) up to the limit, on Volta and
//!   newer. "No limit" is the explicit [`crate::NO_LIMIT`], written as
//!   `ResetGpuLockedClocks`; a number is always a lock at that clock, refused
//!   outside the span the driver states (never clamped into it), the top of
//!   the span included as a lock. NVML has no call that reads the limit back,
//!   so Candela shows the one it set ([`Range::unreported`]), kept per card
//!   UUID for the rest of the boot ([`crate::boot`]), so a restart of Candela
//!   doesn't show "no limit" while the card is still locked. The driver moves
//!   the span with the core offset on the card: Candela's own test on an
//!   RTX 3090 (driver 595.112.07, 2026-12-17) read 240..2130 MHz at +0 and
//!   255..2145 at +15 (P0's lowest clock and the maximum both, `nvidia-smi`'s
//!   maximum graphics clock too), while a limit set stays the clock it was set
//!   to. On Windows the maximum leaves the offset out and only P0's lowest
//!   clock moves: an RTX 3090 (driver 621.47, 2026-12-24) read 255..2130 at
//!   +15, an RTX 5090 255..3090 at +30
//!   ([`crate::model::CardBases::top_stays`]).
//!   So the range shown is the span the driver states now, and a limit set
//!   earlier may lie outside it (shown as it is). A write reads the span first
//!   (the one of the latest reading only when that read fails). The automatic
//!   tuning's guard holds the span against stock moved by the offset
//!   (crate::guard::span_shift).
//! - Target temperature: the acoustic threshold (`Get/SetTemperatureThreshold`,
//!   `ACOUSTIC_MIN/CURR/MAX`), what `nvidia-smi -gtt` sets. NVML states no
//!   default: the value first read in this boot stands for it ([`crate::boot`]),
//!   so Reset puts back what the card had before Candela raised it.
//! - Fans: read and set in [`fans`], for the daemon's fan control (a fixed
//!   speed stays when the program that set it stops, so it is handed back).
//! - Not here: memory clock locking (`SetMemoryLockedClocks`, reported to do
//!   nothing on GeForce cards) and the voltage-frequency curve (NVAPI only).
//! - Memory: the bus width (`nvmlDeviceGetMemoryBusWidth`) and size
//!   (`GetMemoryInfo`), from which [`crate::memory`] counts the chips.
//! - Asked as little as will do: on Windows the voltage (NVAPI) is read right
//!   after the core clock, so the two belong together; a light reading (the
//!   crash records') leaves NVAPI out; presence asks for the ids and the
//!   driver's version only; and on Linux neither of the two asks a card that
//!   sleeps (`power/runtime_status`), which a question would wake.
//! - Reading needs no rights; changes need administrator rights (root on Linux).
//!   "Not supported" or "no permission" greys a value out and never fails the GPU.

use crate::backend::{GpuBackend, WriteError};
use crate::model::{Control, FanLive, GpuReading, Live, Range, Setting, Unit, Vendor};
use nvml_wrapper::enum_wrappers::device::{
    Clock, PerformanceState, TemperatureSensor, TemperatureThreshold,
};
use nvml_wrapper::enums::device::{DeviceArchitecture, GpuLockedClocksSetting};
use nvml_wrapper::error::{NvmlError, nvml_sym, nvml_try};
use nvml_wrapper::{Device, Nvml};
use std::collections::HashMap;
use std::time::Instant;

mod fans;

/// Which NVML calls a GPU's clock offsets answered to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OffsetApi {
    /// `nvmlDeviceGet/SetClockOffsets` for P0.
    PerPstate,
    /// `nvmlDeviceGet/SetGpcClkVfOffset` and `...MemClkVfOffset`.
    VfOffset,
}

pub(crate) struct NvmlBackend {
    nvml: Nvml,
    /// By GPU id and setting, from the latest reading (writes use the same calls).
    offset_api: HashMap<(String, Setting), OffsetApi>,
    /// By GPU id, from the latest reading: the lowest and highest core clock a
    /// limit may span (the lowest is the bottom of a locked range). A write
    /// reads the span again (it moves with the core offset); this one stands
    /// in only when that read fails.
    clock_span: HashMap<String, (u32, u32)>,
    /// By GPU id: its fans as last read, and when (read again as
    /// [`crate::fans::reading_due`] says).
    fans_read: HashMap<String, (Instant, Vec<FanLive>)>,
    /// NVAPI's read calls for what NVML lacks (Windows; see `nvml_live`).
    #[cfg(windows)]
    nvapi: Option<candela_smbus::nvapi_monitor::win::Monitor>,
    /// PawnIO's, for what NVAPI lacks too.
    #[cfg(windows)]
    module: crate::nvml_live::ModuleCards,
    /// By NVML's number, from the latest reading: the card's id, its driver's
    /// version and its `power/runtime_status` file (Linux).
    known: HashMap<u32, Known>,
}

/// What the latest reading had of one card.
#[derive(Clone, Debug)]
struct Known {
    id: String,
    driver: Option<String>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    power: Option<std::path::PathBuf>,
}

impl Known {
    /// The card sleeps now (Linux runtime power management): the kernel answers
    /// without waking it.
    fn asleep(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.power
                .as_deref()
                .is_some_and(|p| std::fs::read_to_string(p).is_ok_and(|s| s.trim() == "suspended"))
        }
        #[cfg(not(target_os = "linux"))]
        false
    }
}

/// The `power/runtime_status` file of the card at `pci` (Linux; domain 0, as
/// NVML's bus id gives it here).
fn power_file(pci: Option<&crate::model::Pci>) -> Option<std::path::PathBuf> {
    let p = pci?;
    Some(std::path::PathBuf::from(format!(
        "/sys/bus/pci/devices/0000:{:02x}:{:02x}.{:x}/power/runtime_status",
        p.bus, p.device, p.function
    )))
}

/// Loads NVML: on Windows by full path from System32 (never through the DLL
/// search path), on Linux by its versioned name, then the plain one.
fn load() -> Result<Nvml, NvmlError> {
    #[cfg(windows)]
    {
        let Some(path) = crate::platform::system32("nvml.dll") else {
            return Err(NvmlError::LibraryNotFound);
        };
        Nvml::builder().lib_path(path.as_os_str()).init()
    }
    #[cfg(not(windows))]
    {
        match Nvml::builder()
            .lib_path(std::ffi::OsStr::new("libnvidia-ml.so.1"))
            .init()
        {
            Err(NvmlError::LibloadingError(_)) => Nvml::init(),
            other => other,
        }
    }
}

/// The note when NVIDIA's driver isn't installed.
pub(crate) const NO_DRIVER: &str = "NVIDIA: no NVIDIA driver found";
/// The note when NVIDIA's driver is installed and has no card.
pub(crate) const NO_GPU: &str = "NVIDIA: NVML finds no GPU";

impl NvmlBackend {
    /// Loads NVML. `Err` says why there are no NVIDIA GPUs to tune.
    pub(crate) fn open() -> Result<Self, String> {
        Self::from_loaded(load())
    }

    fn from_loaded(loaded: Result<Nvml, NvmlError>) -> Result<Self, String> {
        let nvml = loaded.map_err(|e| match e {
            NvmlError::LibloadingError(_) | NvmlError::LibraryNotFound => {
                NO_DRIVER.to_string()
            }
            NvmlError::DriverNotLoaded => "NVIDIA: the NVIDIA driver isn't running".to_string(),
            e => format!("NVIDIA: NVML couldn't start: {e}"),
        })?;
        match nvml.device_count() {
            Ok(0) => Err(NO_GPU.into()),
            Ok(_) => Ok(Self {
                nvml,
                offset_api: HashMap::new(),
                clock_span: HashMap::new(),
                known: HashMap::new(),
                fans_read: HashMap::new(),
                #[cfg(windows)]
                nvapi: candela_smbus::nvapi_monitor::win::Monitor::open()
                    .inspect_err(|e| tracing::debug!("GPU: NVAPI not used: {e}"))
                    .ok(),
                #[cfg(windows)]
                module: Default::default(),
            }),
            Err(e) => Err(format!("NVIDIA: NVML can't count the GPUs: {e}")),
        }
    }
}

fn watts(milliwatts: u32) -> f64 {
    f64::from(milliwatts) / 1000.0
}

/// Why a value can't be read, for the website.
fn read_error(e: &NvmlError) -> String {
    match e {
        NvmlError::NotSupported => "This card or driver doesn't offer it".into(),
        NvmlError::FunctionNotFound | NvmlError::FailedToLoadSymbol(_) => {
            "This NVIDIA driver is too old for it".into()
        }
        NvmlError::NoPermission => "The driver doesn't let Candela read it".into(),
        e => format!("The driver answered: {e}"),
    }
}

fn symbol_missing(e: &NvmlError) -> bool {
    matches!(
        e,
        NvmlError::FunctionNotFound | NvmlError::FailedToLoadSymbol(_)
    )
}

fn write_error(e: NvmlError) -> WriteError {
    match e {
        NvmlError::NoPermission => WriteError::NoPermission(if cfg!(windows) {
            "the NVIDIA driver wants administrator rights for this".into()
        } else {
            "the NVIDIA driver wants root for this".into()
        }),
        NvmlError::NotSupported
        | NvmlError::FunctionNotFound
        | NvmlError::FailedToLoadSymbol(_) => {
            WriteError::Unsupported("this card or driver doesn't allow changing it".into())
        }
        NvmlError::InvalidArg => {
            WriteError::Failed("the NVIDIA driver didn't accept the value".into())
        }
        NvmlError::GpuLost | NvmlError::NotFound => {
            WriteError::NotFound("the GPU isn't there any more".into())
        }
        e => WriteError::Failed(format!("the NVIDIA driver answered: {e}")),
    }
}

fn power_limit(dev: &Device<'_>) -> Control {
    let unit = Unit::Watt;
    let limits = match dev.power_management_limit_constraints() {
        Ok(c) => c,
        Err(e) => return Control::unsupported(unit, read_error(&e)),
    };
    let current = match dev.power_management_limit() {
        Ok(c) => c,
        Err(e) => return Control::unsupported(unit, read_error(&e)),
    };
    Control::Supported {
        unit,
        range: Range {
            current: watts(current),
            default: dev.power_management_limit_default().ok().map(watts),
            min: watts(limits.min_limit),
            max: watts(limits.max_limit),
            step: 1.0,
            unreported: false,
        },
    }
}

/// The current offset and its range through the older VF-offset calls.
fn vf_offset(nvml: &Nvml, dev: &Device<'_>, clock: Clock) -> Result<(i32, i32, i32), NvmlError> {
    let (current, range_fn) = match clock {
        Clock::Graphics => (
            dev.gpc_clock_vf_offset()?,
            nvml.lib().nvmlDeviceGetGpcClkMinMaxVfOffset.as_ref(),
        ),
        _ => (
            dev.mem_clock_vf_offset()?,
            nvml.lib().nvmlDeviceGetMemClkMinMaxVfOffset.as_ref(),
        ),
    };
    let range_fn = nvml_sym(range_fn)?;
    let (mut min, mut max) = (0, 0);
    // SAFETY: the handle belongs to this NVML instance, which outlives the call;
    // the function writes one int to each pointer.
    unsafe { nvml_try(range_fn(dev.handle(), &mut min, &mut max))? };
    Ok((current, min, max))
}

fn clock_offset(nvml: &Nvml, dev: &Device<'_>, clock: Clock) -> (Control, Option<OffsetApi>) {
    let supported = |current: i32, min: i32, max: i32| Control::Supported {
        unit: Unit::Mhz,
        range: Range {
            current: f64::from(current),
            default: Some(0.0),
            min: f64::from(min),
            max: f64::from(max),
            step: 1.0,
            unreported: false,
        },
    };
    match dev.clock_offset(clock, PerformanceState::Zero) {
        Ok(o) => (
            supported(
                o.clock_offset_mhz,
                o.min_clock_offset_mhz,
                o.max_clock_offset_mhz,
            ),
            Some(OffsetApi::PerPstate),
        ),
        Err(newer) => match vf_offset(nvml, dev, clock) {
            Ok((current, min, max)) => (supported(current, min, max), Some(OffsetApi::VfOffset)),
            Err(older) => {
                // Name the newer call's answer unless this driver predates it.
                let e = if symbol_missing(&newer) { older } else { newer };
                (Control::unsupported(Unit::Mhz, read_error(&e)), None)
            }
        },
    }
}

/// Whether the architecture predates locked clocks (Volta and newer have them).
fn before_volta(arch: DeviceArchitecture) -> bool {
    matches!(
        arch,
        DeviceArchitecture::Kepler | DeviceArchitecture::Maxwell | DeviceArchitecture::Pascal
    )
}

/// Whether the card's maximum core clock as NVML states it leaves the core
/// offset out: the Windows driver's does (an RTX 3090 and an RTX 5090), the
/// Linux driver's moves with it (the same RTX 3090 model). The tuning's guard
/// takes either ([`crate::guard::sane`]).
const TOP_STAYS: bool = cfg!(windows);

/// The core clock limit's range, from the lowest clock of P0 to the card's
/// maximum, with the limit Candela set ([`crate::NO_LIMIT`] without one). A
/// limit outside the span (the core offset moved the span since it was set)
/// shows as it is: the card still has it.
fn limit_range(low: u32, high: u32, limit: Option<u32>) -> Range {
    Range {
        current: limit.map_or(crate::NO_LIMIT, f64::from),
        default: Some(f64::from(high)),
        min: f64::from(low),
        max: f64::from(high),
        step: 1.0,
        unreported: true,
    }
}

/// The span a core clock limit may take now (P0's lowest clock, the card's
/// maximum), or why there is none.
fn clock_span(dev: &Device<'_>) -> Result<(u32, u32), String> {
    if dev.architecture().is_ok_and(before_volta) {
        return Err("NVIDIA limits core clocks on RTX 20 series (Turing) and newer".into());
    }
    let high = match dev.max_clock_info(Clock::Graphics) {
        Ok(h) if h > 0 => h,
        Ok(_) => return Err("The driver states no maximum core clock".into()),
        Err(e) => return Err(read_error(&e)),
    };
    match dev.min_max_clock_of_pstate(Clock::Graphics, PerformanceState::Zero) {
        Ok((low, _)) if low > 0 && low < high => Ok((low, high)),
        Ok(_) => Err("The driver states no core clock range".into()),
        Err(e) => Err(read_error(&e)),
    }
}

/// The core clock limit, and the span it may take.
fn core_clock_max(dev: &Device<'_>, uuid: &str) -> (Control, Option<(u32, u32)>) {
    match clock_span(dev) {
        Ok((low, high)) => (
            Control::Supported {
                unit: Unit::Mhz,
                range: limit_range(low, high, crate::boot::clock_limit(uuid)),
            },
            Some((low, high)),
        ),
        Err(why) => (Control::unsupported(Unit::Mhz, why), None),
    }
}

/// A core clock limit as the lock's top: a whole number of MHz within the
/// span `low..=high`, never clamped into it (a value outside is refused).
fn limit_value(value: f64, low: u32, high: u32) -> Result<u32, WriteError> {
    if !value.is_finite() || (value - value.round()).abs() > 1e-9 {
        return Err(WriteError::Failed(format!("{value} MHz is no core clock limit")));
    }
    if value < f64::from(low) || value > f64::from(high) {
        return Err(WriteError::Failed(format!(
            "a core clock limit of {value} MHz is outside the {low} to {high} MHz the driver states now"
        )));
    }
    Ok(value as u32)
}

/// The target temperature (NVML's acoustic threshold). NVML states no default:
/// the value first read in this boot stands for it ([`crate::boot`]).
fn temp_target(dev: &Device<'_>, uuid: &str) -> Control {
    let unit = Unit::Celsius;
    let read = |t| dev.temperature_threshold(t);
    match (
        read(TemperatureThreshold::AcousticMin),
        read(TemperatureThreshold::AcousticCurr),
        read(TemperatureThreshold::AcousticMax),
    ) {
        (Ok(min), Ok(current), Ok(max)) if min > 0 && min <= current && current <= max => {
            Control::Supported {
                unit,
                range: Range {
                    current: f64::from(current),
                    default: Some(f64::from(crate::boot::first_temp_target(uuid, current)))
                        .filter(|d| (f64::from(min)..=f64::from(max)).contains(d)),
                    min: f64::from(min),
                    max: f64::from(max),
                    step: 1.0,
                    unreported: false,
                },
            }
        }
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => {
            Control::unsupported(unit, read_error(&e))
        }
        _ => Control::unsupported(unit, "The driver states no usable target temperature"),
    }
}

/// The memory temperature (`NVML_FI_DEV_MEMORY_TEMP` through
/// `nvmlDeviceGetFieldValues`): mostly data-centre cards with HBM have it; others
/// answer that the field isn't supported, which gives `None`.
fn memory_temp(dev: &Device<'_>) -> Option<f64> {
    use nvml_wrapper::enums::device::SampleValue;
    use nvml_wrapper::structs::device::FieldId;
    use nvml_wrapper::sys_exports::field_id::NVML_FI_DEV_MEMORY_TEMP;
    let sample = dev
        .field_values_for(&[FieldId(NVML_FI_DEV_MEMORY_TEMP)])
        .ok()?
        .pop()?
        .ok()?;
    let t = match sample.value.ok()? {
        SampleValue::U32(t) => f64::from(t),
        SampleValue::U64(t) => t as f64,
        SampleValue::I64(t) => t as f64,
        SampleValue::F64(t) => t,
    };
    (t > 0.0 && t < 150.0).then_some(t)
}

/// The card's live values. `fans_read`: its fans as last read, and when; read anew here
/// when due ([`crate::fans::reading_due`]). `voltage` is asked right after the core clock,
/// so a clock change between the two can't make one look like the other's (NVML has none:
/// NVAPI's on Windows).
fn live(
    nvml: &Nvml,
    dev: &Device<'_>,
    fans_read: &mut Option<(Instant, Vec<FanLive>)>,
    voltage: impl FnOnce() -> Option<f64>,
) -> Live {
    let fans = dev.num_fans().unwrap_or(0);
    let core_clock_mhz = dev.clock_info(Clock::Graphics).ok().map(f64::from);
    let core_voltage_mv = voltage();
    let mut live = Live {
        core_clock_mhz,
        core_voltage_mv,
        mem_clock_mhz: dev.clock_info(Clock::Memory).ok().map(f64::from),
        sm_clock_mhz: dev.clock_info(Clock::SM).ok().map(f64::from),
        video_clock_mhz: dev.clock_info(Clock::Video).ok().map(f64::from),
        power_w: dev.power_usage().ok().map(watts),
        temp_c: dev.temperature(TemperatureSensor::Gpu).ok().map(f64::from),
        // NVML has no hot spot temperature; on Windows NVAPI's read adds it
        // (`nvml_live::add_nvapi`), and PawnIO's module where the driver locks it
        // (RTX 50; `nvml_live::ModuleCards`).
        hotspot_c: None,
        vram_temp_c: memory_temp(dev),
        ..Live::default()
    };
    let now = Instant::now();
    if crate::fans::reading_due(fans_read.as_ref().map(|(at, _)| *at), crate::fans::readings_wanted(), now) {
        *fans_read = Some((now, crate::nvml_live::fans(dev, fans)));
    }
    live.fans = fans_read.as_ref().map(|(_, f)| f.clone()).unwrap_or_default();
    crate::nvml_live::add(&mut live, dev);
    // The first fan's, as read with the others (each fan reading costs the driver
    // ~0.7 ms of a processor: not twice).
    live.fan_percent = live.fans.first().and_then(|f| f.percent);
    live.fan_rpm = live.fans.first().and_then(|f| f.rpm);
    if let Ok(f) = crate::nvml_fields::read(nvml, dev) {
        live.power_module_w = f.power_module_w;
        live.power_memory_w = f.power_memory_w;
        live.pcie_errors = f.pcie;
    }
    live
}

impl GpuBackend for NvmlBackend {
    fn name(&self) -> &'static str {
        "NVML"
    }

    fn read(&mut self) -> Vec<GpuReading> {
        self.read_with(true)
    }

    fn read_light(&mut self) -> Vec<GpuReading> {
        self.read_with(false)
    }

    fn presence(&mut self) -> Vec<(String, Option<String>)> {
        let driver = self.nvml.sys_driver_version().ok();
        let count = self.nvml.device_count().unwrap_or(0);
        let mut out = Vec::with_capacity(count as usize);
        for index in 0..count {
            if let Some(k) = self.known.get(&index).filter(|k| k.asleep()) {
                out.push((k.id.clone(), k.driver.clone()));
                continue;
            }
            if let Some(uuid) = self.nvml.device_by_index(index).ok().and_then(|d| d.uuid().ok()) {
                out.push((format!("nvml:{uuid}"), driver.clone()));
            }
        }
        out
    }

    fn write(&mut self, id: &str, setting: Setting, value: f64) -> Result<(), WriteError> {
        self.write_setting(id, setting, value)
    }

    fn read_fans(&mut self) -> Vec<crate::fans::GpuFans> {
        fans::read(&self.nvml)
    }

    fn set_fan(
        &mut self,
        id: &str,
        index: u32,
        speed: crate::fans::FanSpeed,
    ) -> Result<(), WriteError> {
        fans::set(&self.nvml, id, index, speed)
    }
}

impl NvmlBackend {
    /// Every card read now; without `full`, without NVAPI and without the cards
    /// that sleep (Linux).
    fn read_with(&mut self, full: bool) -> Vec<GpuReading> {
        let asleep: Vec<u32> = if full {
            Vec::new()
        } else {
            self.known.iter().filter(|(_, k)| k.asleep()).map(|(i, _)| *i).collect()
        };
        let nvml = &self.nvml;
        let apis = &mut self.offset_api;
        apis.clear();
        self.clock_span.clear();
        let driver_version = nvml.sys_driver_version().ok();
        let count = nvml.device_count().unwrap_or(0);
        let mut out = Vec::with_capacity(count as usize);
        self.known.retain(|i, _| asleep.contains(i));
        // The fans of the cards read now (a card gone forgets its own).
        let mut seen_fans = HashMap::new();
        for index in 0..count {
            if asleep.contains(&index) {
                continue;
            }
            let Ok(dev) = nvml.device_by_index(index) else {
                continue;
            };
            let Ok(uuid) = dev.uuid() else {
                continue;
            };
            let id = format!("nvml:{uuid}");
            let (clock_max, span) = core_clock_max(&dev, &uuid);
            if let Some(span) = span {
                self.clock_span.insert(id.clone(), span);
            }
            let name = dev.name().unwrap_or_else(|_| format!("NVIDIA GPU {index}"));
            let name = if name.starts_with("NVIDIA") {
                name
            } else {
                format!("NVIDIA {name}")
            };
            let (core_offset, core_api) = clock_offset(nvml, &dev, Clock::Graphics);
            let (mem_offset, mem_api) = clock_offset(nvml, &dev, Clock::Memory);
            let mut notes = Vec::new();
            if [core_api, mem_api].contains(&Some(OffsetApi::PerPstate)) {
                notes.push(
                    "Clock offsets apply to the highest performance state (P0), the one games run in."
                        .to_string(),
                );
            }
            if span.is_some() {
                notes.push(
                    "The NVIDIA driver can't report a core clock limit: Candela shows the one it set in this boot. A limit set by another program (nvidia-smi -lgc) isn't shown; Reset removes any limit."
                        .to_string(),
                );
            }
            let pci = crate::nvml_live::pci(&dev);
            #[cfg(windows)]
            let mut nvapi = self.nvapi.as_mut().filter(|_| full);
            #[cfg(windows)]
            let voltage = || crate::nvml_live::nvapi_voltage(nvapi.as_deref_mut(), pci.as_ref(), &name);
            #[cfg(not(windows))]
            let voltage = || None;
            let mut fans_read = self.fans_read.remove(&id);
            #[allow(unused_mut)]
            let mut live = live(nvml, &dev, &mut fans_read, voltage);
            if let Some(f) = fans_read {
                seen_fans.insert(id.clone(), f);
            }
            #[cfg(windows)]
            crate::nvml_live::add_nvapi(nvapi, &mut live, pci.as_ref(), &name);
            self.known.insert(index, Known { id: id.clone(), driver: driver_version.clone(), power: power_file(pci.as_ref()) });
            let memory = crate::memory::MemoryFacts {
                bus_width_bits: dev.memory_bus_width().ok().filter(|b| *b > 0),
                vram_mb: live.vram_total_mb,
                ..crate::memory::MemoryFacts::default()
            };
            #[cfg(windows)]
            self.module.add(&mut live, pci.as_ref(), &name);
            for (setting, api) in [
                (Setting::CoreOffset, core_api),
                (Setting::MemOffset, mem_api),
            ] {
                if let Some(api) = api {
                    apis.insert((id.clone(), setting), api);
                }
            }
            out.push(GpuReading {
                id,
                vendor: Vendor::Nvidia,
                backend: "nvml",
                name,
                driver_version: driver_version.clone(),
                experimental: false,
                live,
                power_limit: power_limit(&dev),
                core_offset,
                mem_offset,
                extra: vec![
                    (Setting::CoreClockMax, clock_max),
                    (Setting::TempTarget, temp_target(&dev, &uuid)),
                ],
                writes_need_admin: true,
                factory_reset: false,
                notes,
                pci,
                memory,
                bases: crate::model::CardBases {
                    top_stays: TOP_STAYS,
                    ..crate::model::CardBases::default()
                },
            });
        }
        self.fans_read = seen_fans;
        out
    }

    fn write_setting(&mut self, id: &str, setting: Setting, value: f64) -> Result<(), WriteError> {
        let uuid = id
            .strip_prefix("nvml:")
            .ok_or_else(|| WriteError::NotFound(format!("{id} is not an NVIDIA GPU")))?;
        let mut dev = self.nvml.device_by_uuid(uuid).map_err(write_error)?;
        let clock = match setting {
            Setting::PowerLimit => {
                let milliwatts = (value * 1000.0).round() as u32;
                return dev
                    .set_power_management_limit(milliwatts)
                    .map_err(write_error);
            }
            Setting::CoreClockMax => {
                if crate::is_no_limit(value) {
                    dev.reset_gpu_locked_clocks().map_err(write_error)?;
                    crate::boot::set_clock_limit(uuid, None);
                    return Ok(());
                }
                // The span now: read first (the offset may have moved it since
                // the latest reading), that reading's only if the read fails.
                let (low, high) = match clock_span(&dev) {
                    Ok(span) => {
                        self.clock_span.insert(id.to_string(), span);
                        span
                    }
                    Err(why) => *self.clock_span.get(id).ok_or_else(|| {
                        WriteError::Failed(format!(
                            "the core clock limit's range can't be read: {why}"
                        ))
                    })?,
                };
                let max = limit_value(value, low, high)?;
                dev.set_gpu_locked_clocks(GpuLockedClocksSetting::Numeric {
                    min_clock_mhz: low,
                    max_clock_mhz: max,
                })
                .map_err(write_error)?;
                crate::boot::set_clock_limit(uuid, Some(max));
                return Ok(());
            }
            Setting::TempTarget => {
                return dev
                    .set_temperature_threshold(
                        TemperatureThreshold::AcousticCurr,
                        value.round() as i32,
                    )
                    .map_err(write_error);
            }
            Setting::CoreOffset => Clock::Graphics,
            Setting::MemOffset => Clock::Memory,
            other => {
                return Err(WriteError::Unsupported(format!(
                    "NVIDIA cards have no {} setting",
                    other.label()
                )));
            }
        };
        let mhz = value.round() as i32;
        match self.offset_api.get(&(id.to_string(), setting)) {
            Some(OffsetApi::PerPstate) => dev.set_clock_offset(clock, PerformanceState::Zero, mhz),
            Some(OffsetApi::VfOffset) if clock == Clock::Graphics => {
                dev.set_gpc_clock_vf_offset(mhz)
            }
            Some(OffsetApi::VfOffset) => dev.set_mem_clock_vf_offset(mhz),
            None => {
                return Err(WriteError::Unsupported(
                    "this card or driver doesn't allow changing it".into(),
                ));
            }
        }
        .map_err(write_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_read_as_reasons() {
        assert_eq!(
            read_error(&NvmlError::NotSupported),
            "This card or driver doesn't offer it"
        );
        assert!(symbol_missing(&NvmlError::FailedToLoadSymbol("x".into())));
        assert!(matches!(
            write_error(NvmlError::NoPermission),
            WriteError::NoPermission(_)
        ));
        assert!(matches!(
            write_error(NvmlError::NotSupported),
            WriteError::Unsupported(_)
        ));
        assert!(matches!(
            write_error(NvmlError::GpuLost),
            WriteError::NotFound(_)
        ));
        assert!(matches!(
            write_error(NvmlError::InvalidArg),
            WriteError::Failed(_)
        ));
    }

    /// A limit is a number within the span, never clamped into it; a limit
    /// set earlier shows as it is, also outside a span the offset moved since.
    #[test]
    fn limits_are_refused_outside_the_span_and_shown_as_set() {
        assert_eq!(limit_value(2000.0, 240, 2130), Ok(2000));
        assert_eq!(limit_value(2130.0, 240, 2130), Ok(2130), "the top is a lock too");
        assert_eq!(limit_value(240.0, 240, 2130), Ok(240));
        for bad in [200.0, 239.0, 2131.0, 2000.5, f64::NAN, crate::NO_LIMIT] {
            assert!(limit_value(bad, 240, 2130).is_err(), "{bad}");
        }
        let r = limit_range(255, 2145, None);
        assert!(crate::is_no_limit(r.current) && r.max == 2145.0 && r.unreported);
        assert_eq!(limit_range(255, 2145, Some(2000)).current, 2000.0);
        // A lock of 245 MHz from before +15 moved the span to 255..: still the lock.
        assert_eq!(limit_range(255, 2145, Some(245)).current, 245.0);
        assert_eq!(limit_range(240, 2130, Some(2140)).current, 2140.0);
    }

    /// Without an NVIDIA driver, opening fails with a note, never a panic.
    #[test]
    fn no_driver_is_a_note() {
        let missing = Nvml::builder()
            .lib_path(std::ffi::OsStr::new("candela-test-no-such-nvml-library"))
            .init();
        let note = NvmlBackend::from_loaded(missing)
            .err()
            .expect("no library, no NVML");
        assert_eq!(note, "NVIDIA: no NVIDIA driver found");
        let not_running = NvmlBackend::from_loaded(Err(NvmlError::DriverNotLoaded)).err();
        assert_eq!(
            not_running.as_deref(),
            Some("NVIDIA: the NVIDIA driver isn't running")
        );
    }

    /// Reads the NVIDIA GPUs of the machine running the tests, if it has any, and
    /// checks the readings make sense. Reads only: nothing is ever written here.
    #[test]
    fn reads_this_machine_without_writing() {
        let mut backend = match NvmlBackend::open() {
            Ok(b) => b,
            Err(why) => {
                eprintln!("no NVIDIA GPU to read: {why}");
                return;
            }
        };
        let gpus = backend.read();
        assert!(!gpus.is_empty());
        for g in &gpus {
            eprintln!(
                "{} {} driver {:?}\n  live {:?}\n  power {:?}\n  core {:?}\n  mem {:?}",
                g.id, g.name, g.driver_version, g.live, g.power_limit, g.core_offset, g.mem_offset
            );
            assert!(g.id.starts_with("nvml:GPU-"), "{}", g.id);
            for setting in Setting::ALL {
                if let Some(r) = g.control(setting).and_then(Control::range) {
                    assert!(r.min <= r.max, "{setting:?} {r:?}");
                    assert!(
                        crate::is_no_limit(r.current)
                            || (r.current >= r.min - 1e-9 && r.current <= r.max + 1e-9),
                        "{setting:?} {r:?}"
                    );
                }
            }
        }
        // NVML's field values on this machine: every GeForce card since Pascal
        // counts PCIe replays; the clocks of every domain read.
        for g in &gpus {
            eprintln!(
                "  sm {:?} video {:?} module {:?} memory {:?} pcie {:?}",
                g.live.sm_clock_mhz, g.live.video_clock_mhz, g.live.power_module_w, g.live.power_memory_w, g.live.pcie_errors
            );
            assert!(g.live.sm_clock_mhz.is_some() && g.live.video_clock_mhz.is_some());
            assert!(g.live.pcie_errors.iter().any(|c| c.id == "replay"));
        }
        // The same GPUs, in the same order, a second time.
        let again: Vec<String> = backend.read().into_iter().map(|g| g.id).collect();
        assert_eq!(again, gpus.iter().map(|g| g.id.clone()).collect::<Vec<_>>());

        // The older offset calls (the range ones through the loaded library) agree
        // with the newer ones where a driver has both.
        for (index, g) in gpus.iter().enumerate() {
            let dev = backend.nvml.device_by_index(index as u32).unwrap();
            for (clock, control) in [
                (Clock::Graphics, &g.core_offset),
                (Clock::Memory, &g.mem_offset),
            ] {
                match vf_offset(&backend.nvml, &dev, clock) {
                    Ok((current, min, max)) => {
                        eprintln!("  VF offset {clock:?}: {current} in {min}..{max}");
                        assert!(min <= current && current <= max);
                        if let Some(r) = control.range() {
                            assert_eq!(f64::from(current), r.current, "{clock:?}");
                        }
                    }
                    Err(e) => eprintln!("  VF offset {clock:?}: {e}"),
                }
            }
        }
    }
}
