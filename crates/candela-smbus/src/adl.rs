//! AMD's ADL on Windows: a Radeon graphics card's OEM I²C line (lighting) and
//! its PMLog sensors (temperatures, load, power, fan, clocks; read only).
//!
//! `atiadlxx.dll` (installed with the AMD driver, in System32) exports
//! `ADL2_Display_WriteAndReadI2C`, which runs one transfer on one of a GPU's I²C
//! lines. Board makers wire RGB controllers to the OEM line
//! (`ADL_DL_I2C_LINE_OEM`), which OpenRGB's ADL bus uses for ASUS's ENE controller;
//! Candela does the same. ADL runs in user mode; no extra driver is needed.
//!
//! The `ADLI2C` and `AdapterInfo` layouts and the constants are from AMD's MIT
//! licensed ADL SDK (github.com/GPUOpen-LibrariesAndSDKs/display-library:
//! `adl_structures.h`, `adl_defines.h`). How SMBus transactions map onto it is the
//! documented behaviour of OpenRGB's ADL bus (read only to learn it): a read puts the
//! SMBus command in `iOffset`; a write sends the command as the first data byte.
//!
//! One ADL context serves the whole process ([`win::Api::shared`]): the lighting
//! driver, the sensor source and the GPU page all go through it and through its
//! lock, so ADL is normally not loaded twice with separate contexts. The one
//! exception is a card opened afresh after it was lost ([`win::Api::renewed`]):
//! it gets a new context, which the next users share, while the old one lives on
//! until its last holder lets go.
//!
//! The PMLog sensors: `ADL2_New_QueryPMLogData_Get` (the Overdrive 8 API, Radeon
//! RX 5000 and newer) fills an `ADLPMLogDataOutput`, one `ADLSingleSensorData`
//! (`supported`, `value`) per `ADL_PMLOG_SENSORS` index. Layouts and indices are
//! from `adl_structures.h` and `adl_defines.h` of the same SDK. Nothing is written
//! through this path. `ADL2_Adapter_DedicatedVRAMUsage_Get` gives the VRAM in use
//! and `ADL2_Adapter_ASICFamilyType_Get` tells an integrated GPU (the Radeon in a
//! Ryzen processor) from a graphics card.

use crate::bus::{Bus, Op, Reply};
use crate::pci::PciIds;
use candela_core::{DeviceError, DeviceResult};
use std::ffi::{c_char, c_int};

/// `ADL_DL_I2C_LINE_OEM`: the line ASUS puts the lighting controller on.
pub const LINE_OEM: c_int = 1;
pub const ACTION_READ: c_int = 1;
pub const ACTION_WRITE: c_int = 2;
/// Bus speed in kHz, as OpenRGB sets it.
pub const SPEED_KHZ: c_int = 100;
/// `ADL_DL_I2C_MAXWRITEDATASIZE`.
pub const MAX_WRITE: usize = 12;
/// `ADL_DL_I2C_MAXDATASIZE`.
pub const MAX_READ: usize = 24;
/// `ADL_MAX_PATH`.
pub const MAX_PATH: usize = 256;

/// `ADL_PMLOG_MAX_SENSORS` (`adl_defines.h`): the length of the sensor array.
pub const PMLOG_MAX_SENSORS: usize = 256;
/// `ADL_PMLOG_CLK_GFXCLK` (`ADL_PMLOG_SENSORS` in `adl_defines.h`): the graphics
/// clock, in MHz.
pub const PMLOG_CLK_GFXCLK: usize = 1;
/// `ADL_PMLOG_CLK_MEMCLK`: the memory clock, in MHz.
pub const PMLOG_CLK_MEMCLK: usize = 2;
/// `ADL_PMLOG_TEMPERATURE_EDGE`: the edge of the die, in °C.
pub const PMLOG_TEMPERATURE_EDGE: usize = 8;
/// `ADL_PMLOG_TEMPERATURE_MEM`: the memory (VRAM), in °C.
pub const PMLOG_TEMPERATURE_MEM: usize = 9;
/// `ADL_PMLOG_TEMPERATURE_VRVDDC`: the core (VDDC) voltage regulator, in °C.
pub const PMLOG_TEMPERATURE_VRVDDC: usize = 10;
/// `ADL_PMLOG_TEMPERATURE_VRMVDD`: the memory (MVDD) voltage regulator, in °C.
pub const PMLOG_TEMPERATURE_VRMVDD: usize = 11;
/// `ADL_PMLOG_FAN_RPM`.
pub const PMLOG_FAN_RPM: usize = 14;
/// `ADL_PMLOG_FAN_PERCENTAGE`: the fan's speed in percent of its maximum.
pub const PMLOG_FAN_PERCENTAGE: usize = 15;
/// `ADL_PMLOG_INFO_ACTIVITY_GFX`: the graphics engine's load, in percent.
pub const PMLOG_INFO_ACTIVITY_GFX: usize = 19;
/// `ADL_PMLOG_INFO_ACTIVITY_MEM`: the memory controller's load, in percent.
pub const PMLOG_INFO_ACTIVITY_MEM: usize = 20;
/// `ADL_PMLOG_GFX_VOLTAGE`: the graphics core voltage, in mV.
pub const PMLOG_GFX_VOLTAGE: usize = 21;
/// `ADL_PMLOG_ASIC_POWER`: the chip's power draw, in W (on RDNA 3 the total
/// graphics power, TGP).
pub const PMLOG_ASIC_POWER: usize = 23;
/// `ADL_PMLOG_TEMPERATURE_VRSOC`: the SoC voltage regulator, in °C.
pub const PMLOG_TEMPERATURE_VRSOC: usize = 24;
/// `ADL_PMLOG_TEMPERATURE_VRMVDD0` and `_VRMVDD1`: a card's two memory voltage
/// regulators, in °C.
pub const PMLOG_TEMPERATURE_VRMVDD0: usize = 25;
pub const PMLOG_TEMPERATURE_VRMVDD1: usize = 26;
/// `ADL_PMLOG_TEMPERATURE_HOTSPOT`: the hottest point of the die (junction), in °C.
pub const PMLOG_TEMPERATURE_HOTSPOT: usize = 27;
/// `ADL_PMLOG_TEMPERATURE_HOTSPOT_GCD`: the hot spot of the graphics die of a
/// chiplet GPU (Navi 31 and 32), in °C.
pub const PMLOG_TEMPERATURE_HOTSPOT_GCD: usize = 50;
/// `ADL_PMLOG_TEMPERATURE_HOTSPOT_MCD`: the hottest memory cache die of a chiplet
/// GPU, in °C. Not the VRAM.
pub const PMLOG_TEMPERATURE_HOTSPOT_MCD: usize = 51;
/// `ADL_PMLOG_BOARD_POWER`: the whole board's power draw, in W (newer drivers).
pub const PMLOG_BOARD_POWER: usize = 73;

/// The PMLog sensors' names (`ADL_PMLOG_SENSORS`), for the debug log.
pub fn pmlog_sensor_name(sensor: usize) -> &'static str {
    const NAMES: [&str; 75] = [
        "MAXTYPES", "CLK_GFXCLK", "CLK_MEMCLK", "CLK_SOCCLK", "CLK_UVDCLK1", "CLK_UVDCLK2",
        "CLK_VCECLK", "CLK_VCNCLK", "TEMPERATURE_EDGE", "TEMPERATURE_MEM", "TEMPERATURE_VRVDDC",
        "TEMPERATURE_VRMVDD", "TEMPERATURE_LIQUID", "TEMPERATURE_PLX", "FAN_RPM", "FAN_PERCENTAGE",
        "SOC_VOLTAGE", "SOC_POWER", "SOC_CURRENT", "INFO_ACTIVITY_GFX", "INFO_ACTIVITY_MEM",
        "GFX_VOLTAGE", "MEM_VOLTAGE", "ASIC_POWER", "TEMPERATURE_VRSOC", "TEMPERATURE_VRMVDD0",
        "TEMPERATURE_VRMVDD1", "TEMPERATURE_HOTSPOT", "TEMPERATURE_GFX", "TEMPERATURE_SOC",
        "GFX_POWER", "GFX_CURRENT", "TEMPERATURE_CPU", "CPU_POWER", "CLK_CPUCLK",
        "THROTTLER_STATUS", "CLK_VCN1CLK1", "CLK_VCN1CLK2", "SMART_POWERSHIFT_CPU",
        "SMART_POWERSHIFT_DGPU", "BUS_SPEED", "BUS_LANES", "TEMPERATURE_LIQUID0",
        "TEMPERATURE_LIQUID1", "CLK_FCLK", "THROTTLER_STATUS_CPU", "SSPAIRED_ASICPOWER",
        "SSTOTAL_POWERLIMIT", "SSAPU_POWERLIMIT", "SSDGPU_POWERLIMIT", "TEMPERATURE_HOTSPOT_GCD",
        "TEMPERATURE_HOTSPOT_MCD", "THROTTLE_PERCENTAGE_TEMP_GFX", "THROTTLE_PERCENTAGE_TEMP_MEM",
        "THROTTLE_PERCENTAGE_TEMP_VR", "THROTTLE_PERCENTAGE_POWER", "THROTTLE_PERCENTAGE_TDC",
        "THROTTLE_PERCENTAGE_VMAX", "BUS_CURR_MAX_SPEED", "RESERVED_1", "RESERVED_2", "RESERVED_3",
        "RESERVED_4", "RESERVED_5", "RESERVED_6", "RESERVED_7", "RESERVED_8", "RESERVED_9",
        "RESERVED_10", "RESERVED_11", "RESERVED_12", "CLK_NPUCLK", "NPU_BUSY_AVG", "BOARD_POWER",
        "TEMPERATURE_INTAKE",
    ];
    NAMES.get(sensor).copied().unwrap_or("?")
}

/// `ADLSingleSensorData` from `adl_structures.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AdlSingleSensorData {
    pub supported: c_int,
    pub value: c_int,
}

/// `ADLPMLogDataOutput` from `adl_structures.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AdlPmLogDataOutput {
    pub size: c_int,
    pub sensors: [AdlSingleSensorData; PMLOG_MAX_SENSORS],
}

impl Default for AdlPmLogDataOutput {
    fn default() -> Self {
        Self {
            size: size_of::<Self>() as c_int,
            sensors: [AdlSingleSensorData::default(); PMLOG_MAX_SENSORS],
        }
    }
}

impl AdlPmLogDataOutput {
    /// One sensor's value: `None` when the index is out of range or the card or
    /// driver marks it unsupported.
    pub fn value(&self, sensor: usize) -> Option<i32> {
        self.sensors.get(sensor).filter(|s| s.supported != 0).map(|s| s.value)
    }

    /// Every sensor the card marks supported, with its raw value, for the debug log.
    pub fn supported(&self) -> Vec<(usize, i32)> {
        (0..PMLOG_MAX_SENSORS).filter_map(|i| self.value(i).map(|v| (i, v))).collect()
    }

    /// The readings Candela takes from the PMLog, each only where the card marks
    /// it supported and its value is plausible: drivers leave 0 (and sometimes -1
    /// or 65535) in sensors they list but don't fill.
    pub fn readings(&self) -> PmLog {
        let within = |sensor, range: std::ops::RangeInclusive<i32>| {
            self.value(sensor).filter(|v| range.contains(v)).map(f64::from)
        };
        // Nothing on a GPU reads 150 °C or more; 0 is a sensor left empty.
        let temp = |sensor| within(sensor, 1..=149);
        // Navi 31 and 32 (the chiplet GPUs) may give the graphics die's hot spot
        // only in the GCD sensor.
        let hotspot_c = temp(PMLOG_TEMPERATURE_HOTSPOT).or_else(|| temp(PMLOG_TEMPERATURE_HOTSPOT_GCD));
        PmLog {
            edge_c: temp(PMLOG_TEMPERATURE_EDGE),
            hotspot_c,
            vram_c: temp(PMLOG_TEMPERATURE_MEM),
            mcd_hotspot_c: temp(PMLOG_TEMPERATURE_HOTSPOT_MCD),
            vr_core_c: temp(PMLOG_TEMPERATURE_VRVDDC),
            vr_soc_c: temp(PMLOG_TEMPERATURE_VRSOC),
            // One memory regulator, or the hotter of two.
            vr_mem_c: temp(PMLOG_TEMPERATURE_VRMVDD).or_else(|| {
                match (temp(PMLOG_TEMPERATURE_VRMVDD0), temp(PMLOG_TEMPERATURE_VRMVDD1)) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                }
            }),
            gfx_clock_mhz: within(PMLOG_CLK_GFXCLK, 1..=10_000),
            mem_clock_mhz: within(PMLOG_CLK_MEMCLK, 1..=20_000),
            // A fan standing still (zero RPM at idle) reads 0.
            fan_rpm: within(PMLOG_FAN_RPM, 0..=20_000),
            fan_pct: within(PMLOG_FAN_PERCENTAGE, 0..=100),
            gfx_load_pct: within(PMLOG_INFO_ACTIVITY_GFX, 0..=100),
            mem_load_pct: within(PMLOG_INFO_ACTIVITY_MEM, 0..=100),
            gfx_mv: within(PMLOG_GFX_VOLTAGE, 1..=2_000),
            asic_power_w: within(PMLOG_ASIC_POWER, 1..=2_000),
            board_power_w: within(PMLOG_BOARD_POWER, 1..=2_000),
        }
    }
}

/// One card's PMLog readings, in °C, MHz, RPM, %, mV and W; `None` where the card
/// has no such sensor (or left it empty).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PmLog {
    pub edge_c: Option<f64>,
    /// The die's hot spot (junction); the graphics die's on a chiplet GPU.
    pub hotspot_c: Option<f64>,
    pub vram_c: Option<f64>,
    /// The hottest memory cache die of a chiplet GPU (Navi 31 and 32).
    pub mcd_hotspot_c: Option<f64>,
    /// The voltage regulators: the core's, the SoC's, and the memory's (the
    /// hotter of two where the card has two).
    pub vr_core_c: Option<f64>,
    pub vr_soc_c: Option<f64>,
    pub vr_mem_c: Option<f64>,
    pub gfx_clock_mhz: Option<f64>,
    pub mem_clock_mhz: Option<f64>,
    pub fan_rpm: Option<f64>,
    pub fan_pct: Option<f64>,
    pub gfx_load_pct: Option<f64>,
    pub mem_load_pct: Option<f64>,
    pub gfx_mv: Option<f64>,
    /// The chip's power (TGP on RDNA 3).
    pub asic_power_w: Option<f64>,
    /// The whole board's, where the driver reports it.
    pub board_power_w: Option<f64>,
}

impl PmLog {
    /// Whether the card reports anything Candela reads.
    pub fn is_empty(&self) -> bool {
        *self == PmLog::default()
    }
}

/// `ADL_ASIC_DISCRETE` (`adl_defines.h`).
pub const ASIC_DISCRETE: c_int = 1 << 0;
/// `ADL_ASIC_INTEGRATED`.
pub const ASIC_INTEGRATED: c_int = 1 << 1;

/// Whether `ADL2_Adapter_ASICFamilyType_Get`'s answer says integrated: `None`
/// when neither the integrated nor the discrete bit is valid and set.
pub fn integrated_from_asic(types: c_int, valids: c_int) -> Option<bool> {
    let set = types & valids;
    if set & ASIC_INTEGRATED != 0 {
        Some(true)
    } else if set & ASIC_DISCRETE != 0 {
        Some(false)
    } else {
        None
    }
}

/// `ADLI2C` from `adl_structures.h`.
#[repr(C)]
#[derive(Debug)]
pub struct AdlI2c {
    pub size: c_int,
    pub line: c_int,
    /// 7-bit address shifted left by one.
    pub address: c_int,
    pub offset: c_int,
    pub action: c_int,
    pub speed: c_int,
    pub data_size: c_int,
    pub data: *mut c_char,
}

/// `AdapterInfo` from `adl_structures.h`, with the fields only Windows has.
#[repr(C)]
pub struct AdapterInfo {
    pub size: c_int,
    pub adapter_index: c_int,
    pub udid: [c_char; MAX_PATH],
    pub bus_number: c_int,
    pub device_number: c_int,
    pub function_number: c_int,
    pub vendor_id: c_int,
    pub adapter_name: [c_char; MAX_PATH],
    pub display_name: [c_char; MAX_PATH],
    pub present: c_int,
    pub exist: c_int,
    pub driver_path: [c_char; MAX_PATH],
    pub driver_path_ext: [c_char; MAX_PATH],
    pub pnp_string: [c_char; MAX_PATH],
    pub os_display_index: c_int,
}

/// How one [`Op`] maps onto an ADL transfer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub read: bool,
    /// `iOffset`: the SMBus command of a read (0 for a plain read or any write).
    pub offset: u8,
    /// Bytes to write (command first), or a buffer of the length to read.
    pub data: Vec<u8>,
}

/// Maps an SMBus/I²C transaction onto an ADL transfer: reads carry the command as
/// the offset, writes send it as the first data byte, words go low byte first and
/// an SMBus block write sends its length byte before the data.
pub fn request(op: &Op) -> DeviceResult<Request> {
    let write = |data: Vec<u8>| Request {
        read: false,
        offset: 0,
        data,
    };
    let read = |offset: u8, len: usize| Request {
        read: true,
        offset,
        data: vec![0; len],
    };
    let req = match op {
        Op::ReadByte { .. } => read(0, 1),
        Op::ReadByteData { cmd, .. } => read(*cmd, 1),
        Op::WriteByteData { cmd, value, .. } => write(vec![*cmd, *value]),
        Op::ReadWordData { cmd, .. } => read(*cmd, 2),
        Op::WriteWordData { cmd, value, .. } => {
            let [lo, hi] = value.to_le_bytes();
            write(vec![*cmd, lo, hi])
        }
        Op::ReadBlockData { .. } => {
            return Err(DeviceError::Unsupported("SMBus block reads over ADL".into()));
        }
        Op::WriteBlockData { cmd, data, .. } => {
            let mut bytes = vec![*cmd, data.len() as u8];
            bytes.extend_from_slice(data);
            write(bytes)
        }
        Op::I2cRead { len, .. } => read(0, *len),
        Op::I2cWrite { data, .. } => write(data.clone()),
        Op::ReadI2cBlock { cmd, len, .. } => read(*cmd, *len),
    };
    let max = if req.read { MAX_READ } else { MAX_WRITE };
    if req.data.is_empty() || req.data.len() > max {
        return Err(DeviceError::Unsupported(format!(
            "a {}-byte transfer over ADL (1 to {max} bytes)",
            req.data.len()
        )));
    }
    Ok(req)
}

/// Decodes the bytes a read returned.
pub fn reply(op: &Op, data: &[u8]) -> DeviceResult<Reply> {
    let short = || DeviceError::Protocol(format!("ADL returned {} bytes for {op:?}", data.len()));
    Ok(match op {
        Op::ReadByte { .. } | Op::ReadByteData { .. } => Reply::Byte(*data.first().ok_or_else(short)?),
        Op::ReadWordData { .. } => match data {
            [lo, hi, ..] => Reply::Word(u16::from_le_bytes([*lo, *hi])),
            _ => return Err(short()),
        },
        Op::I2cRead { .. } | Op::ReadI2cBlock { .. } => Reply::Block(data.to_vec()),
        _ => Reply::Done,
    })
}

/// A failed ADL status as a device error.
pub fn status_error(status: i32) -> DeviceError {
    let name = match status {
        -1 => "ADL_ERR (often: no acknowledge)",
        -2 => "ADL_ERR_NOT_INIT",
        -3 => "ADL_ERR_INVALID_PARAM",
        -5 => "ADL_ERR_INVALID_ADL_IDX",
        -8 => "ADL_ERR_NOT_SUPPORTED",
        -10 => "ADL_ERR_DISABLED_ADAPTER",
        _ => "",
    };
    match status {
        -5 | -10 => DeviceError::Disconnected,
        _ => DeviceError::Io(format!("ADL I2C status {status} {name}").trim_end().to_string()),
    }
}

/// Why ADL no longer reaches the card, for a status [`status_error`] turns into
/// [`DeviceError::Disconnected`]; `None` for any other status.
pub fn lost_because(status: i32) -> Option<String> {
    match status {
        -5 => Some("the AMD driver no longer knows the card's adapter (ADL status -5, invalid adapter index)".into()),
        -10 => Some("the AMD driver reports the card's adapter disabled (ADL status -10)".into()),
        _ => None,
    }
}

/// Vendor, device and subsystem ids from an adapter's PnP id
/// (`PCI\VEN_1002&DEV_744C&SUBSYS_05061043&REV_C8\...`). The subsystem field is the
/// subsystem device id followed by the subsystem vendor id.
pub fn parse_pnp(pnp: &str) -> Option<PciIds> {
    let upper = pnp.to_ascii_uppercase();
    let field = |key: &str, len: usize| {
        let at = upper.find(key)? + key.len();
        upper.get(at..at + len)
    };
    let hex = |s: &str| u16::from_str_radix(s, 16).ok();
    let subsys = field("SUBSYS_", 8)?;
    Some(PciIds {
        vendor: hex(field("VEN_", 4)?)?,
        device: hex(field("DEV_", 4)?)?,
        subsystem_vendor: hex(&subsys[4..])?,
        subsystem_device: hex(&subsys[..4])?,
    })
}

/// One GPU as ADL lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    /// ADL's adapter index, which the I²C call takes.
    pub index: i32,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
    pub ids: Option<PciIds>,
    /// The name ADL gives it ("AMD Radeon RX 7900 XTX").
    pub name: String,
    /// Its PnP id as ADL states it.
    pub pnp: String,
    /// An integrated GPU (in the processor), from ADL's ASIC family type; `None`
    /// where the driver doesn't say.
    pub integrated: Option<bool>,
}

/// ADL lists a GPU once per display output: keeps the first entry of each PCI
/// function.
pub fn distinct_gpus(all: Vec<Adapter>) -> Vec<Adapter> {
    let mut out: Vec<Adapter> = Vec::new();
    for a in all {
        if !out.iter().any(|o| (o.bus, o.device, o.function) == (a.bus, a.device, a.function)) {
            out.push(a);
        }
    }
    out
}

/// The ADL I²C call: the real one on Windows, a fake in tests.
pub trait AdlI2cIo: Send {
    fn write_and_read(&mut self, info: &mut AdlI2c) -> i32;
}

/// One Radeon card's OEM I²C line.
pub struct AdlBus<A: AdlI2cIo> {
    api: A,
    label: String,
    /// Why the card was lost, after a status that means it ([`lost_because`]).
    lost: Option<String>,
}

impl<A: AdlI2cIo> AdlBus<A> {
    pub fn new(api: A, label: impl Into<String>) -> Self {
        Self {
            api,
            label: label.into(),
            lost: None,
        }
    }
}

impl<A: AdlI2cIo> Bus for AdlBus<A> {
    fn describe(&self) -> String {
        self.label.clone()
    }

    fn lost_because(&self) -> Option<String> {
        self.lost.clone()
    }

    fn execute(&mut self, op: &Op) -> DeviceResult<Reply> {
        let mut req = request(op)?;
        let mut info = AdlI2c {
            size: size_of::<AdlI2c>() as c_int,
            line: LINE_OEM,
            address: c_int::from(op.addr()) << 1,
            offset: c_int::from(req.offset),
            action: if req.read { ACTION_READ } else { ACTION_WRITE },
            speed: SPEED_KHZ,
            data_size: req.data.len() as c_int,
            data: req.data.as_mut_ptr().cast(),
        };
        let status = self.api.write_and_read(&mut info);
        if status != 0 {
            if let Some(why) = lost_because(status) {
                self.lost = Some(why);
            }
            return Err(status_error(status));
        }
        if req.read { reply(op, &req.data) } else { Ok(Reply::Done) }
    }
}

/// Why ADL gives no PMLog for an adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PmlogError {
    /// This driver has no `ADL2_New_QueryPMLogData_Get`.
    Missing,
    /// Its status.
    Failed(i32),
}

impl PmlogError {
    /// Whether the answer stays the same however often it is asked
    /// (`ADL_ERR_NOT_SUPPORTED`: the graphics in many Ryzen processors).
    pub fn is_final(self) -> bool {
        matches!(self, Self::Missing | Self::Failed(-8))
    }
}

impl std::fmt::Display for PmlogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => write!(f, "this AMD driver lacks ADL2_New_QueryPMLogData_Get"),
            Self::Failed(-8) => write!(f, "ADL2_New_QueryPMLogData_Get: not supported (-8)"),
            Self::Failed(status) => write!(f, "ADL2_New_QueryPMLogData_Get failed ({status})"),
        }
    }
}

/// The adapters that have no PMLog, so they aren't asked for it at every reading.
#[derive(Clone, Debug, Default)]
pub struct WithoutPmlog(Vec<i32>);

impl WithoutPmlog {
    /// Whether `adapter` said it has none.
    pub fn has(&self, adapter: i32) -> bool {
        self.0.contains(&adapter)
    }

    /// Notes what `adapter` answered; true the first time it says it has none.
    pub fn note(&mut self, adapter: i32, why: PmlogError) -> bool {
        let new = why.is_final() && !self.has(adapter);
        if new {
            self.0.push(adapter);
        }
        new
    }
}

#[cfg(windows)]
pub mod win {
    use super::*;
    use std::ffi::c_void;
    use std::sync::Arc;
    use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};

    unsafe extern "C" {
        fn malloc(size: usize) -> *mut c_void;
    }

    /// ADL's memory callback (`ADL_MAIN_MALLOC_CALLBACK`, `__stdcall`: the same as C
    /// on x64). ADL frees nothing Candela gets, as no call used here returns memory.
    extern "system" fn alloc(size: c_int) -> *mut c_void {
        // SAFETY: the C runtime's malloc; ADL owns the block.
        unsafe { malloc(usize::try_from(size).unwrap_or(0)) }
    }

    type Context = *mut c_void;
    type AllocFn = extern "system" fn(c_int) -> *mut c_void;
    type CreateFn = unsafe extern "C" fn(AllocFn, c_int, *mut Context) -> c_int;
    type DestroyFn = unsafe extern "C" fn(Context) -> c_int;
    type CountFn = unsafe extern "C" fn(Context, *mut c_int) -> c_int;
    type InfoFn = unsafe extern "C" fn(Context, *mut AdapterInfo, c_int) -> c_int;
    type I2cFn = unsafe extern "C" fn(Context, c_int, *mut AdlI2c) -> c_int;
    type PmLogFn = unsafe extern "C" fn(Context, c_int, *mut AdlPmLogDataOutput) -> c_int;
    type IntOutFn = unsafe extern "C" fn(Context, c_int, *mut c_int) -> c_int;
    type AsicFn = unsafe extern "C" fn(Context, c_int, *mut c_int, *mut c_int) -> c_int;

    /// The process's one ADL context while anybody holds it.
    static SHARED: std::sync::Mutex<std::sync::Weak<Api>> = std::sync::Mutex::new(std::sync::Weak::new());

    /// `atiadlxx.dll` with an ADL2 context.
    pub struct Api {
        module: HMODULE,
        context: Context,
        /// Held around every call on the context: ADL doesn't promise that one
        /// context may be used from several threads at once (two cards are two bus
        /// threads).
        lock: std::sync::Mutex<()>,
        destroy: DestroyFn,
        count: CountFn,
        info: InfoFn,
        i2c: I2cFn,
        /// `ADL2_New_QueryPMLogData_Get`, where the driver has it.
        pmlog: Option<PmLogFn>,
        /// `ADL2_Adapter_DedicatedVRAMUsage_Get`, where the driver has it.
        vram_usage: Option<IntOutFn>,
        /// `ADL2_Adapter_ASICFamilyType_Get`, where the driver has it.
        asic_type: Option<AsicFn>,
    }

    // The context and module are plain handles; every call on them holds `lock`.
    unsafe impl Send for Api {}
    unsafe impl Sync for Api {}

    impl Drop for Api {
        fn drop(&mut self) {
            // SAFETY: the context was created in `load`; both are released once.
            unsafe {
                (self.destroy)(self.context);
                FreeLibrary(self.module);
            }
        }
    }

    impl Api {
        /// The process's ADL context: the one already open, else a new one. It
        /// is closed when the last holder drops it.
        pub fn shared() -> Result<Arc<Api>, String> {
            let mut held = SHARED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(api) = held.upgrade() {
                return Ok(api);
            }
            let api = Self::load()?;
            *held = Arc::downgrade(&api);
            Ok(api)
        }

        /// A new ADL context, which becomes the process's from now on: for a card
        /// opened afresh after it was lost (a driver reset may leave the old
        /// context's adapter list or state behind). Whoever holds the old context
        /// (the sensor source, the GPU page) keeps it, with its own lock, until it
        /// lets go of it; whoever asks next gets the new one. Each context has its
        /// own lock, so calls on the two never share one.
        pub fn renewed() -> Result<Arc<Api>, String> {
            let mut held = SHARED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let api = Self::load()?;
            *held = Arc::downgrade(&api);
            Ok(api)
        }

        fn load() -> Result<Arc<Api>, String> {
            let name: Vec<u16> = "atiadlxx.dll".encode_utf16().chain(Some(0)).collect();
            // SAFETY: NUL-terminated name, looked up in System32 only.
            let module = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
            if module.is_null() {
                return Err("atiadlxx.dll not found (is the AMD driver installed?)".into());
            }
            let fail = |msg: String| {
                // SAFETY: loaded above, not used afterwards.
                unsafe { FreeLibrary(module) };
                Err(msg)
            };
            // SAFETY: NUL-terminated names; the module is loaded.
            let get = |n: &std::ffi::CStr| unsafe { GetProcAddress(module, n.as_ptr().cast()) };
            let found = (
                get(c"ADL2_Main_Control_Create"),
                get(c"ADL2_Main_Control_Destroy"),
                get(c"ADL2_Adapter_NumberOfAdapters_Get"),
                get(c"ADL2_Adapter_AdapterInfo_Get"),
                get(c"ADL2_Display_WriteAndReadI2C"),
            );
            let (Some(create), Some(destroy), Some(count), Some(info), Some(i2c)) = found else {
                return fail("this AMD driver lacks the ADL functions Candela needs".into());
            };
            let pmlog = get(c"ADL2_New_QueryPMLogData_Get");
            let vram_usage = get(c"ADL2_Adapter_DedicatedVRAMUsage_Get");
            let asic_type = get(c"ADL2_Adapter_ASICFamilyType_Get");
            type Raw = unsafe extern "system" fn() -> isize;
            // SAFETY (all transmutes): each export has the ADL SDK's C signature.
            let (create, destroy, count, info, i2c, pmlog, vram_usage, asic_type) = unsafe {
                (
                    std::mem::transmute::<Raw, CreateFn>(create),
                    std::mem::transmute::<Raw, DestroyFn>(destroy),
                    std::mem::transmute::<Raw, CountFn>(count),
                    std::mem::transmute::<Raw, InfoFn>(info),
                    std::mem::transmute::<Raw, I2cFn>(i2c),
                    pmlog.map(|f| std::mem::transmute::<Raw, PmLogFn>(f)),
                    vram_usage.map(|f| std::mem::transmute::<Raw, IntOutFn>(f)),
                    asic_type.map(|f| std::mem::transmute::<Raw, AsicFn>(f)),
                )
            };
            let mut context: Context = std::ptr::null_mut();
            // SAFETY: valid callback and out pointer; 1 = connected adapters only.
            let status = unsafe { create(alloc, 1, &mut context) };
            if status != 0 || context.is_null() {
                return fail(format!("ADL2_Main_Control_Create failed ({status})"));
            }
            Ok(Arc::new(Api {
                module,
                context,
                lock: std::sync::Mutex::new(()),
                destroy,
                count,
                info,
                i2c,
                pmlog,
                vram_usage,
                asic_type,
            }))
        }

        /// One card's PMLog as the driver fills it (see
        /// [`AdlPmLogDataOutput::readings`]). Reads only.
        pub fn pmlog(&self, adapter: i32) -> Result<AdlPmLogDataOutput, PmlogError> {
            let Some(pmlog) = self.pmlog else {
                return Err(PmlogError::Missing);
            };
            let mut out = AdlPmLogDataOutput::default();
            let status = {
                let _held = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                // SAFETY: valid context and adapter index; `out` is a whole
                // ADLPMLogDataOutput with its size set.
                unsafe { pmlog(self.context, adapter, &mut out) }
            };
            if status != 0 {
                return Err(PmlogError::Failed(status));
            }
            Ok(out)
        }

        /// The card's dedicated memory in use, in MB; `None` where the driver
        /// lacks the call or it fails. Reads only.
        pub fn vram_used_mb(&self, adapter: i32) -> Option<i32> {
            let f = self.vram_usage?;
            let mut mb: c_int = -1;
            let _held = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // SAFETY: valid context and adapter index; writes one int.
            let status = unsafe { f(self.context, adapter, &mut mb) };
            (status == 0 && mb >= 0).then_some(mb)
        }

        /// Whether the adapter is an integrated GPU, by its ASIC family type.
        /// The caller holds `lock`.
        fn integrated_locked(&self, adapter: i32) -> Option<bool> {
            let f = self.asic_type?;
            let (mut types, mut valids): (c_int, c_int) = (0, 0);
            // SAFETY: valid context and adapter index; writes two ints.
            let status = unsafe { f(self.context, adapter, &mut types, &mut valids) };
            if status != 0 {
                return None;
            }
            integrated_from_asic(types, valids)
        }

        /// Every GPU ADL lists, once each, with its PCI ids where its PnP id has them.
        pub fn gpus(&self) -> Result<Vec<Adapter>, String> {
            let _held = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut n: c_int = 0;
            // SAFETY: valid context and out pointer.
            let status = unsafe { (self.count)(self.context, &mut n) };
            if status != 0 {
                return Err(format!("ADL2_Adapter_NumberOfAdapters_Get failed ({status})"));
            }
            let n = usize::try_from(n).unwrap_or(0).min(256);
            if n == 0 {
                return Ok(Vec::new());
            }
            // SAFETY: AdapterInfo is plain integers and byte arrays: all zeros is valid.
            let mut infos: Vec<AdapterInfo> = (0..n).map(|_| unsafe { std::mem::zeroed() }).collect();
            for i in &mut infos {
                i.size = size_of::<AdapterInfo>() as c_int;
            }
            let bytes = (n * size_of::<AdapterInfo>()) as c_int;
            // SAFETY: room for `n` entries of the size given.
            let status = unsafe { (self.info)(self.context, infos.as_mut_ptr(), bytes) };
            if status != 0 {
                return Err(format!("ADL2_Adapter_AdapterInfo_Get failed ({status})"));
            }
            let text = |s: &[c_char]| {
                let b: Vec<u8> = s.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
                String::from_utf8_lossy(&b).into_owned()
            };
            Ok(distinct_gpus(
                infos
                    .iter()
                    .map(|i| Adapter {
                        index: i.adapter_index,
                        bus: i.bus_number as u8,
                        device: i.device_number as u8,
                        function: i.function_number as u8,
                        ids: parse_pnp(&text(&i.pnp_string)),
                        name: text(&i.adapter_name).trim().to_string(),
                        pnp: text(&i.pnp_string),
                        integrated: None,
                    })
                    .collect(),
            )
            .into_iter()
            .map(|mut g| {
                g.integrated = self.integrated_locked(g.index);
                g
            })
            .collect())
        }
    }

    /// One card's OEM I²C line through ADL.
    pub(crate) struct Line {
        api: Arc<Api>,
        adapter: c_int,
    }

    impl Line {
        pub(crate) fn new(api: Arc<Api>, adapter: i32) -> Self {
            Self { api, adapter }
        }
    }

    impl AdlI2cIo for Line {
        fn write_and_read(&mut self, info: &mut AdlI2c) -> i32 {
            let _held = self.api.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // SAFETY: valid context and adapter index; `info` points at a live buffer
            // of `data_size` bytes (see AdlBus::execute).
            unsafe { (self.api.i2c)(self.api.context, self.adapter, info) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;
    use std::sync::{Arc, Mutex};

    /// Integrated graphics that say "not supported" every time are asked once; a
    /// failure that may pass doesn't count.
    #[test]
    fn an_adapter_without_pmlog_is_asked_once() {
        let mut without = WithoutPmlog::default();
        assert!(!without.note(1, PmlogError::Failed(-1)));
        assert!(!without.has(1));
        assert!(without.note(1, PmlogError::Failed(-8)), "said once");
        assert!(!without.note(1, PmlogError::Failed(-8)));
        assert!(without.has(1) && !without.has(0));
        assert!(without.note(0, PmlogError::Missing));
        assert_eq!(PmlogError::Failed(-8).to_string(), "ADL2_New_QueryPMLogData_Get: not supported (-8)");
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn structures_have_the_adl_sdks_layout() {
        assert_eq!(size_of::<AdlI2c>(), 40);
        assert_eq!(offset_of!(AdlI2c, data_size), 24);
        assert_eq!(offset_of!(AdlI2c, data), 32);
        assert_eq!(size_of::<AdapterInfo>(), 9 * 4 + 256 * 6);
        assert_eq!(offset_of!(AdapterInfo, bus_number), 264);
        assert_eq!(offset_of!(AdapterInfo, pnp_string), 1312);
        assert_eq!(size_of::<AdlPmLogDataOutput>(), 4 + 256 * 8);
        assert_eq!(offset_of!(AdlPmLogDataOutput, sensors), 4);
    }

    #[test]
    fn pmlog_values_by_sensor_index() {
        let mut out = AdlPmLogDataOutput::default();
        assert_eq!(out.size, 2052);
        let mut set = |i: usize, value| out.sensors[i] = AdlSingleSensorData { supported: 1, value };
        set(PMLOG_TEMPERATURE_EDGE, 54);
        set(PMLOG_TEMPERATURE_HOTSPOT, 71);
        set(PMLOG_TEMPERATURE_MEM, 66);
        assert_eq!(out.value(PMLOG_TEMPERATURE_HOTSPOT), Some(71));
        assert_eq!(out.value(1), None, "unsupported");
        assert_eq!(out.value(PMLOG_MAX_SENSORS), None, "past the array");
        let r = out.readings();
        assert_eq!((r.edge_c, r.hotspot_c, r.vram_c), (Some(54.0), Some(71.0), Some(66.0)));
        assert_eq!(out.supported(), [(8, 54), (9, 66), (27, 71)]);
        // A value the card marks unsupported is ignored, whatever it holds; so are
        // the zeros some drivers leave in listed sensors.
        out.sensors[PMLOG_TEMPERATURE_MEM].supported = 0;
        out.sensors[PMLOG_TEMPERATURE_HOTSPOT].value = 0;
        let t = out.readings();
        assert_eq!((t.hotspot_c, t.vram_c, t.edge_c), (None, None, Some(54.0)));
    }

    /// The PMLog of an RX 7900 XTX (Navi 31) under load, simulated with the
    /// sensors RDNA 3 cards report: the hot spot only in the GCD sensor, the board
    /// power missing (older driver), the chip's power (TGP) there.
    fn navi31_under_load() -> AdlPmLogDataOutput {
        let mut out = AdlPmLogDataOutput::default();
        for (i, value) in [
            (PMLOG_CLK_GFXCLK, 2_498),
            (PMLOG_CLK_MEMCLK, 1_249),
            (PMLOG_TEMPERATURE_EDGE, 63),
            (PMLOG_TEMPERATURE_MEM, 74),
            (PMLOG_FAN_RPM, 1_712),
            (PMLOG_FAN_PERCENTAGE, 41),
            (PMLOG_INFO_ACTIVITY_GFX, 97),
            (PMLOG_INFO_ACTIVITY_MEM, 58),
            (PMLOG_GFX_VOLTAGE, 1_063),
            (PMLOG_ASIC_POWER, 338),
            (PMLOG_TEMPERATURE_HOTSPOT, 0),
            (PMLOG_TEMPERATURE_HOTSPOT_GCD, 86),
            (PMLOG_TEMPERATURE_HOTSPOT_MCD, 71),
            (PMLOG_TEMPERATURE_VRVDDC, 68),
            (PMLOG_TEMPERATURE_VRSOC, 55),
            (PMLOG_TEMPERATURE_VRMVDD0, 61),
            (PMLOG_TEMPERATURE_VRMVDD1, 64),
        ] {
            out.sensors[i] = AdlSingleSensorData { supported: 1, value };
        }
        // Listed but unsupported: ignored whatever it holds.
        out.sensors[PMLOG_BOARD_POWER] = AdlSingleSensorData { supported: 0, value: 65_535 };
        out
    }

    #[test]
    fn rdna3_pmlog_readings() {
        let r = navi31_under_load().readings();
        assert_eq!(
            r,
            PmLog {
                edge_c: Some(63.0),
                hotspot_c: Some(86.0),
                vram_c: Some(74.0),
                mcd_hotspot_c: Some(71.0),
                vr_core_c: Some(68.0),
                vr_soc_c: Some(55.0),
                vr_mem_c: Some(64.0),
                gfx_clock_mhz: Some(2_498.0),
                mem_clock_mhz: Some(1_249.0),
                fan_rpm: Some(1_712.0),
                fan_pct: Some(41.0),
                gfx_load_pct: Some(97.0),
                mem_load_pct: Some(58.0),
                gfx_mv: Some(1_063.0),
                asic_power_w: Some(338.0),
                board_power_w: None,
            }
        );
        // The hot spot sensor wins over the GCD's where it is filled.
        let mut out = navi31_under_load();
        out.sensors[PMLOG_TEMPERATURE_HOTSPOT].value = 88;
        assert_eq!(out.readings().hotspot_c, Some(88.0));
        // Sentinels drivers leave in listed sensors are dropped.
        for (i, v) in [(PMLOG_FAN_PERCENTAGE, 255), (PMLOG_ASIC_POWER, -1), (PMLOG_CLK_GFXCLK, 0)] {
            out.sensors[i].value = v;
        }
        let r = out.readings();
        assert_eq!((r.fan_pct, r.asic_power_w, r.gfx_clock_mhz), (None, None, None));
        assert!(AdlPmLogDataOutput::default().readings().is_empty());
        assert_eq!(pmlog_sensor_name(PMLOG_TEMPERATURE_HOTSPOT_GCD), "TEMPERATURE_HOTSPOT_GCD");
        assert_eq!(pmlog_sensor_name(PMLOG_BOARD_POWER), "BOARD_POWER");
        assert_eq!(pmlog_sensor_name(300), "?");
    }

    #[test]
    fn asic_family_type_tells_integrated_gpus() {
        assert_eq!(integrated_from_asic(ASIC_INTEGRATED, ASIC_INTEGRATED | ASIC_DISCRETE), Some(true));
        assert_eq!(integrated_from_asic(ASIC_DISCRETE, ASIC_INTEGRATED | ASIC_DISCRETE), Some(false));
        assert_eq!(integrated_from_asic(ASIC_INTEGRATED, 0), None, "a bit that isn't valid says nothing");
        assert_eq!(integrated_from_asic(0, -1), None);
    }

    #[test]
    fn pnp_ids_give_the_cards_pci_ids() {
        let ids = parse_pnp(r"PCI\VEN_1002&DEV_744C&SUBSYS_05061043&REV_C8\6&1A2B3C4D&0&00000019").unwrap();
        assert_eq!(
            ids,
            PciIds {
                vendor: 0x1002,
                device: 0x744C,
                subsystem_vendor: 0x1043,
                subsystem_device: 0x0506
            }
        );
        assert_eq!(parse_pnp(r"pci\ven_1002&dev_744c&subsys_05061043"), Some(ids));
        assert!(parse_pnp(r"PCI\VEN_1002&DEV_744C").is_none());
        assert!(parse_pnp(r"PCI\VEN_10G2&DEV_744C&SUBSYS_05061043").is_none());
        assert!(parse_pnp("").is_none());
    }

    #[test]
    fn one_entry_per_gpu() {
        let a = |index, bus| Adapter {
            index,
            bus,
            device: 0,
            function: 0,
            ids: None,
            name: String::new(),
            pnp: String::new(),
            integrated: None,
        };
        let got = distinct_gpus(vec![a(0, 3), a(1, 3), a(2, 3), a(3, 8), a(4, 3), a(5, 8)]);
        assert_eq!(got.iter().map(|g| g.index).collect::<Vec<_>>(), [0, 3]);
    }

    #[derive(Clone, Debug, PartialEq)]
    struct Seen {
        line: i32,
        address: i32,
        offset: i32,
        action: i32,
        speed: i32,
        data: Vec<u8>,
    }

    #[derive(Clone, Default)]
    struct Fake {
        seen: Arc<Mutex<Vec<Seen>>>,
        answer: Vec<u8>,
        status: i32,
    }

    impl AdlI2cIo for Fake {
        fn write_and_read(&mut self, info: &mut AdlI2c) -> i32 {
            assert_eq!(info.size, size_of::<AdlI2c>() as i32);
            // SAFETY: AdlBus passes a live buffer of data_size bytes.
            let data = unsafe { std::slice::from_raw_parts_mut(info.data.cast::<u8>(), info.data_size as usize) };
            self.seen.lock().unwrap().push(Seen {
                line: info.line,
                address: info.address,
                offset: info.offset,
                action: info.action,
                speed: info.speed,
                data: data.to_vec(),
            });
            if info.action == ACTION_READ {
                for (d, a) in data.iter_mut().zip(&self.answer) {
                    *d = *a;
                }
            }
            self.status
        }
    }

    #[test]
    fn ene_transactions_become_the_right_adl_calls() {
        let fake = Fake {
            answer: vec![0x34, 0x12],
            ..Fake::default()
        };
        let mut bus = AdlBus::new(fake.clone(), "AMD ADL adapter 0");
        let a = 0x67;
        assert_eq!(bus.execute(&Op::ReadByte { addr: a }).unwrap(), Reply::Byte(0x34));
        assert_eq!(bus.execute(&Op::ReadByteData { addr: a, cmd: 0xA0 }).unwrap(), Reply::Byte(0x34));
        assert_eq!(bus.execute(&Op::ReadWordData { addr: a, cmd: 0x05 }).unwrap(), Reply::Word(0x1234));
        // The ENE pointer write: register 0x8020, high byte first on the wire.
        bus.execute(&Op::WriteWordData { addr: a, cmd: 0x00, value: 0x2080 }).unwrap();
        bus.execute(&Op::WriteByteData { addr: a, cmd: 0x01, value: 0x01 }).unwrap();
        bus.execute(&Op::WriteBlockData { addr: a, cmd: 0x03, data: vec![1, 2, 3] }).unwrap();
        let seen = fake.seen.lock().unwrap().clone();
        let s = |offset, action, data: &[u8]| Seen {
            line: 1,
            address: 0xCE,
            offset,
            action,
            speed: 100,
            data: data.to_vec(),
        };
        assert_eq!(
            seen,
            [
                s(0, 1, &[0]),
                s(0xA0, 1, &[0]),
                s(0x05, 1, &[0, 0]),
                s(0, 2, &[0x00, 0x80, 0x20]),
                s(0, 2, &[0x01, 0x01]),
                s(0, 2, &[0x03, 3, 1, 2, 3]),
            ]
        );
    }

    #[test]
    fn failures_and_limits() {
        let fake = Fake {
            status: -1,
            ..Fake::default()
        };
        let mut bus = AdlBus::new(fake.clone(), "x");
        assert!(matches!(bus.execute(&Op::ReadByte { addr: 0x67 }), Err(DeviceError::Io(_))));
        assert!(matches!(status_error(-10), DeviceError::Disconnected));
        assert!(matches!(
            bus.execute(&Op::ReadBlockData { addr: 0x67, cmd: 0 }),
            Err(DeviceError::Unsupported(_))
        ));
        assert!(bus.execute(&Op::WriteBlockData { addr: 0x67, cmd: 3, data: vec![0; 11] }).is_err(), "13 bytes");
        assert_eq!(fake.seen.lock().unwrap().len(), 1, "refused transfers never reach ADL");
    }
}
