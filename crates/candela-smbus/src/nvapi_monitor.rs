//! What NVIDIA cards report through NVAPI but not through NVML, read on Windows:
//! the hot spot and memory junction temperatures, the base and boost clocks, and
//! the core voltage.
//!
//! **Read only, user mode.** The three calls below only fill a structure; no NVAPI
//! function that changes anything is looked up here, and no kernel driver or
//! register access is involved.
//!
//! - `NvAPI_GPU_GetAllClockFrequencies` is in NVIDIA's MIT licensed headers
//!   (`nvapi.h`; id 0xDCB616C3 from `nvapi_interface.h`): with the clock type set
//!   to base or boost it returns the clocks the driver runs the card at now, so a
//!   clock offset is included.
//! - The thermal sensors (0x65FE3AAD) are not in NVIDIA's headers: the facts, with
//!   the public write-ups they come from, are in
//!   `docs/protocols/nvapi-thermal-sensors.md` (the id, the 168-byte structure,
//!   the 1/256 °C unit, slot 1 the hot spot, slot 9 the memory junction of GDDR6X
//!   cards, and 0xFF00, the value RTX 50 cards lock the slots to). No public
//!   write-up gives the memory slot of RTX 40 or RTX 50 cards, so there the
//!   memory doesn't come from here. RTX 50 cards lock the hot spot slot today, so
//!   it shows only if a driver unlocks it. PawnIO's signed module gives both
//!   ([`crate::nvidia_temps`]).
//! - `NvAPI_GPU_ClientVoltRailsGetStatus` (0x465F9BCF) is not in NVIDIA's headers
//!   either; its id and layout are LibreHardwareMonitor's (facts only).
//!
//! Each structure's size is part of its version number, so a driver that expects
//! another layout answers "incompatible struct version" instead of writing past
//! the buffer. Every failure is silent: the value is `None` and NVML's stay.

/// `NvAPI_GPU_GetAllClockFrequencies` (`nvapi_interface.h`).
pub const ID_GPU_GET_ALL_CLOCK_FREQUENCIES: u32 = 0xDCB6_16C3;
/// `NvAPI_GPU_ThermalGetSensors`: not in NVIDIA's headers.
pub const ID_GPU_THERMAL_GET_SENSORS: u32 = 0x65FE_3AAD;
/// `NvAPI_GPU_ClientVoltRailsGetStatus`: not in NVIDIA's headers.
pub const ID_GPU_CLIENT_VOLT_RAILS_GET_STATUS: u32 = 0x465F_9BCF;

/// Temperatures of `NvAPI_GPU_ThermalGetSensors`, version 2.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ThermalSensors {
    pub version: u32,
    /// Which of `temps` to fill, one bit each.
    pub mask: u32,
    pub reserved: [i32; 8],
    /// In 1/256 °C.
    pub temps: [i32; 32],
}

pub const THERMAL_SENSORS_VER2: u32 = size_of::<ThermalSensors>() as u32 | (2 << 16);

/// What an RTX 50 card puts in a slot it keeps to itself: 255.0 °C exactly.
pub const LOCKED: i32 = 0xFF00;

impl ThermalSensors {
    pub fn new(mask: u32) -> Self {
        Self {
            version: THERMAL_SENSORS_VER2,
            mask,
            reserved: [0; 8],
            temps: [0; 32],
        }
    }

    /// The structure from the bytes the driver filled (little-endian, 168
    /// bytes), as a debug dump or a test records them. `None` when there are too
    /// few bytes or the version field isn't this structure's.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < size_of::<Self>() {
            return None;
        }
        let word = |i: usize| {
            let b = &bytes[i * 4..i * 4 + 4];
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        };
        if word(0) != THERMAL_SENSORS_VER2 {
            return None;
        }
        let mut t = Self::new(word(1));
        for (i, r) in t.reserved.iter_mut().enumerate() {
            *r = word(2 + i) as i32;
        }
        for (i, v) in t.temps.iter_mut().enumerate() {
            *v = word(10 + i) as i32;
        }
        Some(t)
    }
}

/// One clock domain of `NV_GPU_CLOCK_FREQUENCIES` (`nvapi.h`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ClockDomain {
    /// Bit 0: the domain is present.
    pub present: u32,
    /// In kHz.
    pub khz: u32,
}

/// `NV_GPU_CLOCK_FREQUENCIES_V2` (`nvapi.h`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ClockFrequencies {
    pub version: u32,
    /// Bits 0..4: `NV_GPU_CLOCK_FREQUENCIES_CLOCK_TYPE`.
    pub clock_type: u32,
    pub domains: [ClockDomain; 32],
}

/// `NV_GPU_CLOCK_FREQUENCIES_VER_2` and `_VER_3`: the same layout.
pub const CLOCK_FREQUENCIES_VER2: u32 = size_of::<ClockFrequencies>() as u32 | (2 << 16);
pub const CLOCK_FREQUENCIES_VER3: u32 = size_of::<ClockFrequencies>() as u32 | (3 << 16);
/// `NV_GPU_CLOCK_FREQUENCIES_CURRENT_FREQ`, `_BASE_CLOCK`, `_BOOST_CLOCK`.
pub const CLOCK_TYPE_CURRENT: u32 = 0;
pub const CLOCK_TYPE_BASE: u32 = 1;
pub const CLOCK_TYPE_BOOST: u32 = 2;
/// `NVAPI_GPU_PUBLIC_CLOCK_GRAPHICS`.
pub const DOMAIN_GRAPHICS: usize = 0;

impl ClockFrequencies {
    pub fn new(version: u32, clock_type: u32) -> Self {
        Self {
            version,
            clock_type,
            domains: [ClockDomain::default(); 32],
        }
    }

    /// The domain's clock in MHz, if present.
    pub fn mhz(&self, domain: usize) -> Option<f64> {
        let d = self.domains.get(domain)?;
        (d.present & 1 == 1 && d.khz > 0).then(|| f64::from(d.khz) / 1000.0)
    }
}

/// `NvAPI_GPU_ClientVoltRailsGetStatus`'s structure, version 1 (0x4C bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VoltRailsStatus {
    pub version: u32,
    pub reserved: [u32; 9],
    /// The core voltage in µV, low and high 32 bits.
    pub core_uv: u32,
    pub core_uv_high: u32,
    pub rest: [u32; 7],
}

pub const VOLT_RAILS_STATUS_VER1: u32 = size_of::<VoltRailsStatus>() as u32 | (1 << 16);

impl VoltRailsStatus {
    pub fn new() -> Self {
        Self {
            version: VOLT_RAILS_STATUS_VER1,
            reserved: [0; 9],
            core_uv: 0,
            core_uv_high: 0,
            rest: [0; 7],
        }
    }

    /// The core voltage in mV; `None` when the driver reports 0.
    pub fn core_mv(&self) -> Option<f64> {
        let uv = (u64::from(self.core_uv_high) << 32) | u64::from(self.core_uv);
        (uv > 0 && uv < 5_000_000).then(|| uv as f64 / 1000.0)
    }
}

impl Default for VoltRailsStatus {
    fn default() -> Self {
        Self::new()
    }
}

/// Which slots Candela takes (docs/protocols/nvapi-thermal-sensors.md, section
/// 8): slot 1, the hot spot, on every generation; slot 9, the memory junction,
/// only where the public tests found it (RTX 30 and older).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generation {
    /// RTX 50 and RTX PRO Blackwell: slot 1 locked to 0xFF00 on today's drivers;
    /// the memory slot isn't publicly known.
    Blackwell,
    /// RTX 40: slot 1 the hot spot; the memory slot isn't publicly known.
    Ada,
    /// Older cards: slot 1 the hot spot, slot 9 the memory junction (GDDR6X cards).
    Older,
}

/// The generation, from the name NVML or NVAPI reports.
pub fn generation(name: &str) -> Generation {
    let lower = name.to_ascii_lowercase();
    if lower.contains("geforce rtx 50") || lower.contains("blackwell") {
        Generation::Blackwell
    } else if lower.contains("geforce rtx 40") {
        Generation::Ada
    } else {
        Generation::Older
    }
}

/// The hot spot and memory junction temperatures in °C. A value that is 0, out of
/// range, the RTX 50 lock value or not in `mask` is `None` (the card has no such
/// sensor, or keeps it to itself).
pub fn thermal_values(generation: Generation, t: &ThermalSensors) -> (Option<f64>, Option<f64>) {
    let at = |i: usize| {
        if i >= 32 || t.mask & (1 << i) == 0 || t.temps[i] == LOCKED {
            return None;
        }
        let c = f64::from(t.temps[i]) / 256.0;
        (c > 0.0 && c < 150.0).then_some(c)
    };
    let memory = match generation {
        Generation::Older => at(9),
        Generation::Ada | Generation::Blackwell => None,
    };
    (at(1), memory)
}

/// The widest sensor mask the driver takes: bits 0, 1, 2, ... are tried in turn
/// until one fails (`ok(mask)` reads with a mask of that one bit). 0: no sensors.
pub fn probe_mask(mut ok: impl FnMut(u32) -> bool) -> u32 {
    for bit in 0..32 {
        if !ok(1 << bit) {
            return (1u32 << bit) - 1;
        }
    }
    u32::MAX
}

/// One card's thermal sensors: the mask, found on the first read, and the reads.
/// `call` stands for the NVAPI call: it fills the structure and returns NVAPI's
/// status (0: done).
#[derive(Clone, Copy, Debug, Default)]
pub struct ThermalReader {
    /// The card's sensor mask (`Some(0)`: it has none).
    mask: Option<u32>,
    /// Reads since the mask was found to be 0: asked again after [`ASK_AGAIN`],
    /// as the first read may have come while the driver was starting.
    since: u32,
}

/// Reads (one a second) until a card without sensors is asked again.
const ASK_AGAIN: u32 = 60;

impl ThermalReader {
    /// The hot spot and memory junction now; `(None, None)` when the driver
    /// refuses the call, on any generation or driver, without a word.
    pub fn read(
        &mut self,
        generation: Generation,
        mut call: impl FnMut(&mut ThermalSensors) -> i32,
    ) -> (Option<f64>, Option<f64>) {
        if self.mask == Some(0) {
            self.since += 1;
            if self.since >= ASK_AGAIN {
                *self = Self::default();
            }
        }
        let mut read = |mask: u32| {
            let mut t = ThermalSensors::new(mask);
            (call(&mut t) == 0).then_some(t)
        };
        let mask = *self.mask.get_or_insert_with(|| probe_mask(|m| read(m).is_some()));
        if mask == 0 {
            return (None, None);
        }
        read(mask).map_or((None, None), |t| thermal_values(generation, &t))
    }
}

/// Which of the three calls a read makes: each is a question to the driver of its
/// own, and none is free during a game (`docs/protocols/gpu-undervolt-interfaces.md`,
/// 8.1), so a caller asks only for what it uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    /// The thermal sensors: the hot spot and the memory junction.
    pub thermal: bool,
    /// The base and boost clocks (two calls).
    pub clocks: bool,
    /// The core voltage.
    pub voltage: bool,
}

impl Ask {
    pub const ALL: Ask = Ask { thermal: true, clocks: true, voltage: true };
    pub const VOLTAGE: Ask = Ask { thermal: false, clocks: false, voltage: true };

    /// The thermal call only where it can give a value: RTX 50 cards lock the hot
    /// spot and their memory's slot isn't known ([`thermal_values`]).
    pub fn thermal_for(generation: Generation) -> bool {
        generation != Generation::Blackwell
    }
}

/// One card's values; `None` where the driver doesn't report one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub hotspot_c: Option<f64>,
    pub vram_c: Option<f64>,
    /// The base clock the driver runs the card at now (MHz).
    pub base_mhz: Option<f64>,
    /// The boost clock the driver runs the card at now (MHz), with the current
    /// core clock offset.
    pub boost_mhz: Option<f64>,
    pub core_mv: Option<f64>,
}

/// A status that says the card's handle or NVAPI itself is no longer valid (a
/// driver update or reset): not initialised (-4), an invalid handle (-8), handles
/// invalidated (-10), no physical GPU's handle (-101). The handles are to be
/// listed anew.
pub fn handle_lost(status: i32) -> bool {
    matches!(status, -4 | -8 | -10 | -101)
}

#[cfg(windows)]
pub mod win {
    use super::*;
    use crate::nvapi::win::{Api, GpuHandle};
    use crate::pci::PciAddress;
    use std::ffi::c_void;
    use std::sync::Arc;

    type ThermalFn = unsafe extern "C" fn(*mut c_void, *mut ThermalSensors) -> i32;
    type ClocksFn = unsafe extern "C" fn(*mut c_void, *mut ClockFrequencies) -> i32;
    type VoltFn = unsafe extern "C" fn(*mut c_void, *mut VoltRailsStatus) -> i32;

    struct Gpu {
        handle: GpuHandle,
        address: Option<PciAddress>,
        thermal: ThermalReader,
        /// The clock structure version the driver takes (`Some(0)`: none).
        clock_version: Option<u32>,
    }

    /// NVAPI, loaded, with the three read calls this driver has.
    pub struct Monitor {
        _api: Arc<Api>,
        thermal: Option<ThermalFn>,
        clocks: Option<ClocksFn>,
        volts: Option<VoltFn>,
        gpus: Vec<Gpu>,
        /// A call answered that its handle is no longer valid ([`handle_lost`]).
        lost: bool,
    }

    impl Monitor {
        /// Loads NVAPI and lists the cards. Reads nothing from them yet.
        pub fn open() -> Result<Self, String> {
            let api = Api::shared()?;
            // SAFETY (all three): each pointer is the NVAPI function with that id,
            // whose C signature (cdecl) matches the type.
            let thermal = api
                .function(ID_GPU_THERMAL_GET_SENSORS)
                .map(|p| unsafe { std::mem::transmute::<*mut c_void, ThermalFn>(p) });
            let clocks = api
                .function(ID_GPU_GET_ALL_CLOCK_FREQUENCIES)
                .map(|p| unsafe { std::mem::transmute::<*mut c_void, ClocksFn>(p) });
            let volts = api
                .function(ID_GPU_CLIENT_VOLT_RAILS_GET_STATUS)
                .map(|p| unsafe { std::mem::transmute::<*mut c_void, VoltFn>(p) });
            let gpus = api
                .gpus()?
                .into_iter()
                .map(|g| Gpu {
                    handle: g.handle,
                    address: g.address,
                    thermal: ThermalReader::default(),
                    clock_version: None,
                })
                .collect();
            Ok(Self {
                _api: api,
                thermal,
                clocks,
                volts,
                gpus,
                lost: false,
            })
        }

        /// The values of the card at PCI `bus`:`device` (NVML's PCI info) that
        /// `ask` names; `None` when NVAPI has no card there. `name` picks the
        /// temperature indices (see [`generation`]).
        pub fn read(&mut self, bus: u8, device: u8, name: &str, ask: Ask) -> Option<Sample> {
            let thermal = self.thermal.filter(|_| ask.thermal);
            let clocks = self.clocks.filter(|_| ask.clocks);
            let volts = self.volts.filter(|_| ask.voltage);
            let gpu = self
                .gpus
                .iter_mut()
                .find(|g| g.address.is_some_and(|a| a.bus == bus && a.device == device))?;
            let h = gpu.handle.raw();
            let mut out = Sample::default();
            let lost = std::cell::Cell::new(false);
            let note = |status: i32| {
                if handle_lost(status) {
                    lost.set(true);
                }
                status
            };
            if let Some(f) = thermal {
                // SAFETY: a valid handle and a structure of the size its version states.
                (out.hotspot_c, out.vram_c) = gpu
                    .thermal
                    .read(generation(name), |t| note(unsafe { f(h, t) }));
            }
            if let Some(f) = clocks {
                // SAFETY: as above.
                let read = |version: u32, clock_type: u32| {
                    let mut c = ClockFrequencies::new(version, clock_type);
                    (note(unsafe { f(h, &mut c) }) == 0).then_some(c)
                };
                let version = *gpu.clock_version.get_or_insert_with(|| {
                    [CLOCK_FREQUENCIES_VER3, CLOCK_FREQUENCIES_VER2]
                        .into_iter()
                        .find(|&v| read(v, CLOCK_TYPE_CURRENT).is_some())
                        .unwrap_or(0)
                });
                if version != 0 {
                    out.base_mhz = read(version, CLOCK_TYPE_BASE).and_then(|c| c.mhz(DOMAIN_GRAPHICS));
                    out.boost_mhz =
                        read(version, CLOCK_TYPE_BOOST).and_then(|c| c.mhz(DOMAIN_GRAPHICS));
                }
            }
            if let Some(f) = volts {
                let mut v = VoltRailsStatus::new();
                // SAFETY: as above.
                if note(unsafe { f(h, &mut v) }) == 0 {
                    out.core_mv = v.core_mv();
                }
            }
            self.lost |= lost.get();
            Some(out)
        }

        /// A call answered that its handle or NVAPI is no longer valid: this monitor
        /// is to be dropped and opened again, which lists the cards anew.
        pub fn is_lost(&self) -> bool {
            self.lost
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn only_a_dead_handle_or_library_counts_as_lost() {
        assert!([-4, -8, -10, -101].into_iter().all(handle_lost));
        assert!([0, -1, -3, -5, -9, -104].into_iter().all(|s| !handle_lost(s)));
    }

    #[test]
    fn layouts_match_the_drivers() {
        assert_eq!(size_of::<ThermalSensors>(), 168);
        assert_eq!(THERMAL_SENSORS_VER2, 0x0002_00A8);
        assert_eq!(offset_of!(ThermalSensors, temps), 40);
        assert_eq!(size_of::<ClockFrequencies>(), 264);
        assert_eq!(CLOCK_FREQUENCIES_VER2, 0x0002_0108);
        assert_eq!(CLOCK_FREQUENCIES_VER3, 0x0003_0108);
        assert_eq!(offset_of!(ClockFrequencies, domains), 8);
        assert_eq!(size_of::<VoltRailsStatus>(), 0x4C);
        assert_eq!(VOLT_RAILS_STATUS_VER1, 0x0001_004C);
        assert_eq!(offset_of!(VoltRailsStatus, core_uv), 0x28);
        assert_eq!(offset_of!(VoltRailsStatus, core_uv_high), 0x2C);
        assert_eq!(ID_GPU_GET_ALL_CLOCK_FREQUENCIES, 0xdcb616c3);
    }

    #[test]
    fn rtx_50_cards_are_not_asked_for_their_thermal_sensors() {
        assert!(!Ask::thermal_for(generation("NVIDIA GeForce RTX 5090")));
        assert!(Ask::thermal_for(generation("NVIDIA GeForce RTX 4090")));
        assert!(Ask::thermal_for(generation("NVIDIA GeForce RTX 3090")));
    }

    #[test]
    fn generations_by_name() {
        assert_eq!(generation("NVIDIA GeForce RTX 5090"), Generation::Blackwell);
        assert_eq!(
            generation("NVIDIA RTX PRO 6000 Blackwell Workstation Edition"),
            Generation::Blackwell
        );
        assert_eq!(generation("NVIDIA GeForce RTX 4090"), Generation::Ada);
        assert_eq!(generation("NVIDIA GeForce RTX 3090"), Generation::Older);
    }

    fn sensors(mask: u32, values: &[(usize, f64)]) -> ThermalSensors {
        let mut t = ThermalSensors::new(mask);
        for &(i, c) in values {
            t.temps[i] = (c * 256.0) as i32;
        }
        t
    }

    #[test]
    fn temperatures_by_generation() {
        let t = sensors(0x3FF, &[(0, 40.0), (1, 52.5), (2, 60.0), (7, 64.0), (9, 70.0)]);
        // Slot 1 is the hot spot everywhere; slot 9 the memory only on RTX 30 and
        // older: no publicly known memory slot on RTX 40 and 50.
        assert_eq!(thermal_values(Generation::Older, &t), (Some(52.5), Some(70.0)));
        assert_eq!(thermal_values(Generation::Ada, &t), (Some(52.5), None));
        assert_eq!(thermal_values(Generation::Blackwell, &t), (Some(52.5), None));
        // Outside the mask, zero or absurd: no sensor.
        let t = sensors(0x7, &[(1, 52.5), (2, 0.0), (9, 70.0)]);
        assert_eq!(thermal_values(Generation::Older, &t), (Some(52.5), None));
        let t = sensors(0xFFFF_FFFF, &[(1, 255.0)]);
        assert_eq!(thermal_values(Generation::Ada, &t), (None, None));
    }

    #[test]
    fn a_first_read_that_failed_is_asked_again() {
        let mut reader = ThermalReader::default();
        let refuse = |_: &mut ThermalSensors| -1;
        assert_eq!(reader.read(Generation::Older, refuse), (None, None));
        let mut calls = 0;
        let mut answer = |t: &mut ThermalSensors| {
            calls += 1;
            if t.mask & !0x3FF != 0 {
                return -1;
            }
            t.temps[1] = 50 * 256;
            0
        };
        for _ in 1..ASK_AGAIN {
            assert_eq!(reader.read(Generation::Older, &mut answer), (None, None));
        }
        assert_eq!(reader.read(Generation::Older, &mut answer).0, Some(50.0));
        assert_eq!(calls, 12, "not asked in between");
    }

    /// A dump of the structure as the driver fills it: the version, the mask, the
    /// eight reserved words, then `slots` (in 1/256 °C) and zeros. The layout and
    /// values follow docs/protocols/nvapi-thermal-sensors.md; they are written out
    /// here, not captured from a card.
    fn dump(mask: u32, slots: &[(usize, u32)]) -> Vec<u8> {
        let mut words = [0u32; 42];
        words[0] = THERMAL_SENSORS_VER2;
        words[1] = mask;
        for &(i, raw) in slots {
            words[10 + i] = raw;
        }
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn the_structure_from_its_bytes() {
        // An RTX 3090 (GDDR6X): ten slots, the core 45 °C, the hot spot 57.5 °C,
        // the memory junction 70 °C.
        let bytes = dump(0x3FF, &[(0, 0x2D00), (1, 0x3980), (9, 0x4600)]);
        assert_eq!(bytes.len(), 168);
        assert_eq!(&bytes[..8], &[0xA8, 0x00, 0x02, 0x00, 0xFF, 0x03, 0x00, 0x00]);
        let t = ThermalSensors::from_bytes(&bytes).unwrap();
        assert_eq!((t.mask, t.temps[0], t.temps[1], t.temps[9]), (0x3FF, 0x2D00, 0x3980, 0x4600));
        assert_eq!(thermal_values(Generation::Older, &t), (Some(57.5), Some(70.0)));
        // An RTX 3060 (GDDR6): nine slots, no memory junction.
        let t = ThermalSensors::from_bytes(&dump(0x1FF, &[(0, 0x2A00), (1, 0x3600)])).unwrap();
        assert_eq!(thermal_values(Generation::Older, &t), (Some(54.0), None));
        // A fraction of a degree: 1/256 °C steps.
        let t = ThermalSensors::from_bytes(&dump(0x3, &[(1, 0x3A40)])).unwrap();
        assert_eq!(thermal_values(Generation::Older, &t).0, Some(58.25));
        // Too short, or another structure's version: not this structure.
        assert!(ThermalSensors::from_bytes(&bytes[..167]).is_none());
        let mut other = bytes.clone();
        other[2] = 1;
        assert!(ThermalSensors::from_bytes(&other).is_none());
    }

    #[test]
    fn rtx_50_lock_value_is_no_temperature() {
        // Every slot locked to 0xFF00 (255.0 °C): nothing to show, not 255 °C.
        let locked: Vec<(usize, u32)> = (0..10).map(|i| (i, 0xFF00)).collect();
        let t = ThermalSensors::from_bytes(&dump(0x3FF, &locked)).unwrap();
        assert_eq!(thermal_values(Generation::Blackwell, &t), (None, None));
        assert_eq!(thermal_values(Generation::Older, &t), (None, None));
        // An RTX 50 card whose driver unlocks the hot spot: it shows.
        let t = ThermalSensors::from_bytes(&dump(0x7, &[(0, 0x2E00), (1, 0x3780)])).unwrap();
        assert_eq!(thermal_values(Generation::Blackwell, &t), (Some(55.5), None));
    }

    #[test]
    fn a_refused_call_falls_back_to_nothing() {
        // Old drivers or GPUs without the call: "no implementation" (-104) or
        // "incompatible struct version" (-9) for every mask.
        for status in [-104, -9, -1] {
            let mut calls = 0;
            let mut r = ThermalReader::default();
            let got = r.read(Generation::Older, |_| {
                calls += 1;
                status
            });
            assert_eq!(got, (None, None));
            assert_eq!(calls, 1, "the mask probe stops at slot 0");
            // A card without sensors isn't asked again.
            let got = r.read(Generation::Older, |_| {
                calls += 1;
                0
            });
            assert_eq!((got, calls), ((None, None), 1));
        }
    }

    #[test]
    fn a_call_that_fails_later_shows_nothing_until_it_works_again() {
        let ok = std::cell::Cell::new(true);
        let card = |t: &mut ThermalSensors| {
            if !ok.get() || t.mask >= 1 << 10 {
                return -5;
            }
            t.temps[1] = 0x3980;
            t.temps[9] = 0x4600;
            0
        };
        let mut r = ThermalReader::default();
        assert_eq!(r.read(Generation::Older, card), (Some(57.5), Some(70.0)));
        ok.set(false);
        assert_eq!(r.read(Generation::Older, card), (None, None));
        ok.set(true);
        assert_eq!(r.read(Generation::Older, card), (Some(57.5), Some(70.0)));
    }

    #[test]
    fn mask_probing_stops_at_the_first_refusal() {
        assert_eq!(probe_mask(|m| m < 1 << 10), 0x3FF);
        assert_eq!(probe_mask(|_| false), 0);
        assert_eq!(probe_mask(|_| true), u32::MAX);
    }

    #[test]
    fn clocks_and_voltage() {
        let mut c = ClockFrequencies::new(CLOCK_FREQUENCIES_VER3, CLOCK_TYPE_BOOST);
        c.domains[DOMAIN_GRAPHICS] = ClockDomain {
            present: 1,
            khz: 2_580_000,
        };
        c.domains[4] = ClockDomain {
            present: 0,
            khz: 14_001_000,
        };
        assert_eq!(c.mhz(DOMAIN_GRAPHICS), Some(2580.0));
        assert_eq!(c.mhz(4), None, "not present");
        assert_eq!(c.mhz(40), None);
        let mut v = VoltRailsStatus::new();
        assert_eq!(v.core_mv(), None);
        v.core_uv = 1_050_000;
        assert_eq!(v.core_mv(), Some(1050.0));
    }
}
