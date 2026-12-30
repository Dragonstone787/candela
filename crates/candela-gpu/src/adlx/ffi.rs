//! The parts of AMD's ADLX SDK that Candela calls, laid out like the C
//! declarations of its headers (ADLX 2.0.0.125, MIT licence, Copyright Advanced
//! Micro Devices, Inc.; see THIRD-PARTY-NOTICES): `ADLX.h` (the exported
//! functions), `ADLXDefines.h` (`ADLX_RESULT`, `IADLXInterface`),
//! `ADLXStructures.h` (`ADLX_IntRange`), `ISystem.h`, `ISystem1.h` and
//! `ISystem2.h` (`IADLXSystem`, `IADLXGPU`, `IADLXGPU2`, `IADLXGPUList`),
//! `IGPUTuning.h` (`IADLXGPUTuningServices`), `IGPUManualPowerTuning.h`,
//! `IGPUManualGFXTuning.h`, `IGPUManualVRAMTuning.h`, `IGPUManualFanTuning.h` and
//! `IPerformanceMonitoring.h` (`IADLXPerformanceMonitoringServices`,
//! `IADLXGPUMetrics`).
//!
//! An ADLX object is a pointer to a pointer to its table of methods, in
//! declaration order. Only the slots Candela calls have a type; every slot before
//! them is still listed by name, as an [`Unused`] pointer, so each table keeps the
//! headers' order (the tests check the slot numbers). ADLX locks its interfaces:
//! new methods come as new interfaces (`...1`, `...2_1`), found with
//! `QueryInterface`, so these tables don't change with newer drivers.
//!
//! The methods are `__stdcall` (`extern "system"`), the exported functions
//! `__cdecl` (`extern "C"`); on 64-bit Windows both are the one x64 convention.

#![allow(dead_code)]

use std::ffi::{c_char, c_void};

/// `ADLX_RESULT`.
pub type AdlxResult = i32;

pub const ADLX_OK: AdlxResult = 0;
pub const ADLX_ALREADY_ENABLED: AdlxResult = 1;
pub const ADLX_ALREADY_INITIALIZED: AdlxResult = 2;
pub const ADLX_FAIL: AdlxResult = 3;
pub const ADLX_INVALID_ARGS: AdlxResult = 4;
pub const ADLX_BAD_VER: AdlxResult = 5;
pub const ADLX_UNKNOWN_INTERFACE: AdlxResult = 6;
pub const ADLX_TERMINATED: AdlxResult = 7;
pub const ADLX_ADL_INIT_ERROR: AdlxResult = 8;
pub const ADLX_NOT_FOUND: AdlxResult = 9;
pub const ADLX_INVALID_OBJECT: AdlxResult = 10;
pub const ADLX_ORPHAN_OBJECTS: AdlxResult = 11;
pub const ADLX_NOT_SUPPORTED: AdlxResult = 12;
pub const ADLX_PENDING_OPERATION: AdlxResult = 13;
pub const ADLX_GPU_INACTIVE: AdlxResult = 14;
pub const ADLX_GPU_IN_USE: AdlxResult = 15;
pub const ADLX_TIMEOUT_OPERATION: AdlxResult = 16;
pub const ADLX_NOT_ACTIVE: AdlxResult = 17;
pub const ADLX_RESET_NEEDED: AdlxResult = 18;

/// `ADLX_SUCCEEDED`.
pub fn succeeded(r: AdlxResult) -> bool {
    matches!(r, ADLX_OK | ADLX_ALREADY_ENABLED | ADLX_ALREADY_INITIALIZED)
}

/// `ADLX_MAKE_FULL_VER(2, 0, 0, 125)`: the headers these layouts come from.
pub const ADLX_FULL_VERSION: u64 = (2 << 48) | 125;

/// `adlx_bool` in C: one byte.
pub type AdlxBool = u8;

/// `ADLX_IntRange`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IntRange {
    pub min_value: i32,
    pub max_value: i32,
    pub step: i32,
}

/// A method Candela never calls: only its place in the table matters.
pub type Unused = *const c_void;

/// `struct IADLXFoo { const IADLXFooVtbl *pVtbl; }`.
#[repr(C)]
pub struct Object<V> {
    pub vtbl: *const V,
}

/// `ADLXQueryFullVersion`.
pub type QueryFullVersionFn = unsafe extern "C" fn(full_version: *mut u64) -> AdlxResult;
/// `ADLXInitialize`.
pub type InitializeFn = unsafe extern "C" fn(version: u64, system: *mut *mut System) -> AdlxResult;
/// `ADLXInitialize2`: also returns the ADL mapping, which Candela doesn't use
/// (it belongs to ADLX and is never released by the caller).
pub type Initialize2Fn = unsafe extern "C" fn(
    version: u64,
    system: *mut *mut System,
    mapping: *mut *mut c_void,
) -> AdlxResult;
/// `ADLXTerminate`.
pub type TerminateFn = unsafe extern "C" fn() -> AdlxResult;

/// The first three methods of every reference-counted interface (`IADLXInterface`).
#[repr(C)]
pub struct InterfaceVtbl {
    pub acquire: unsafe extern "system" fn(this: *mut c_void) -> i32,
    pub release: unsafe extern "system" fn(this: *mut c_void) -> i32,
    pub query_interface: unsafe extern "system" fn(
        this: *mut c_void,
        iid: *const u16,
        out: *mut *mut c_void,
    ) -> AdlxResult,
}

/// Tables that start with [`InterfaceVtbl`]: their objects are reference counted.
///
/// # Safety
/// The type must be `#[repr(C)]` with an `InterfaceVtbl` at offset 0.
pub unsafe trait RefCounted {}

unsafe impl RefCounted for InterfaceVtbl {}

/// `IADLXSystem` (`ISystem.h`). Not reference counted: ADLX owns it until
/// `ADLXTerminate`.
#[repr(C)]
pub struct SystemVtbl {
    pub get_hybrid_graphics_type: Unused,
    pub get_gpus:
        unsafe extern "system" fn(this: *mut System, gpus: *mut *mut GpuList) -> AdlxResult,
    pub query_interface: Unused,
    pub get_displays_services: Unused,
    pub get_desktops_services: Unused,
    pub get_gpus_changed_handling: Unused,
    pub enable_log: Unused,
    pub get_3d_settings_services: Unused,
    pub get_gpu_tuning_services: unsafe extern "system" fn(
        this: *mut System,
        services: *mut *mut TuningServices,
    ) -> AdlxResult,
    pub get_performance_monitoring_services: unsafe extern "system" fn(
        this: *mut System,
        services: *mut *mut PerfServices,
    ) -> AdlxResult,
}
pub type System = Object<SystemVtbl>;

/// `IADLXGPU` (`ISystem.h`).
#[repr(C)]
pub struct GpuVtbl {
    pub base: InterfaceVtbl,
    pub vendor_id: Unused,
    pub asic_family_type: Unused,
    pub gpu_type: Unused,
    pub is_external: Unused,
    pub name: unsafe extern "system" fn(this: *mut Gpu, name: *mut *const c_char) -> AdlxResult,
    pub driver_path: Unused,
    pub pnp_string:
        unsafe extern "system" fn(this: *mut Gpu, pnp: *mut *const c_char) -> AdlxResult,
    pub has_desktops: Unused,
    /// `TotalVRAM(adlx_uint* vramMB)`: the video memory in MB.
    pub total_vram: unsafe extern "system" fn(this: *mut Gpu, mb: *mut u32) -> AdlxResult,
    /// `VRAMType(const char** type)`: "GDDR6" and the like.
    pub vram_type:
        unsafe extern "system" fn(this: *mut Gpu, kind: *mut *const c_char) -> AdlxResult,
    pub bios_info: Unused,
    pub device_id: Unused,
    pub revision_id: Unused,
    pub sub_system_id: Unused,
    pub sub_system_vendor_id: Unused,
    pub unique_id: unsafe extern "system" fn(this: *mut Gpu, id: *mut i32) -> AdlxResult,
}
pub type Gpu = Object<GpuVtbl>;
unsafe impl RefCounted for GpuVtbl {}

/// `IADLXGPU2` (`ISystem2.h`), after `IADLXGPU1`'s four methods (`ISystem1.h`).
#[repr(C)]
pub struct Gpu2Vtbl {
    pub gpu: GpuVtbl,
    // IADLXGPU1
    pub pci_bus_type: Unused,
    pub pci_bus_lane_width: Unused,
    pub multi_gpu_mode: Unused,
    pub product_name: Unused,
    // IADLXGPU2
    pub is_power_off: Unused,
    pub power_on: Unused,
    pub start_power_off: Unused,
    pub abort_power_off: Unused,
    pub is_supported_application_list: Unused,
    pub get_applications: Unused,
    pub amd_software_release_date: Unused,
    pub amd_software_edition: Unused,
    pub amd_software_version:
        unsafe extern "system" fn(this: *mut Gpu2, version: *mut *const c_char) -> AdlxResult,
    pub driver_version:
        unsafe extern "system" fn(this: *mut Gpu2, version: *mut *const c_char) -> AdlxResult,
}
pub type Gpu2 = Object<Gpu2Vtbl>;
unsafe impl RefCounted for Gpu2Vtbl {}

/// `IADLXGPUList` (`ISystem.h`): `IADLXList`'s methods, then its own `At`.
#[repr(C)]
pub struct GpuListVtbl {
    pub base: InterfaceVtbl,
    pub size: Unused,
    pub empty: Unused,
    pub begin: unsafe extern "system" fn(this: *mut GpuList) -> u32,
    pub end: unsafe extern "system" fn(this: *mut GpuList) -> u32,
    pub at: Unused,
    pub clear: Unused,
    pub remove_back: Unused,
    pub add_back: Unused,
    pub at_gpu_list: unsafe extern "system" fn(
        this: *mut GpuList,
        location: u32,
        gpu: *mut *mut Gpu,
    ) -> AdlxResult,
}
pub type GpuList = Object<GpuListVtbl>;
unsafe impl RefCounted for GpuListVtbl {}

/// `adlx_bool` out-parameter methods of the tuning services take the GPU.
pub type IsSupportedFn = unsafe extern "system" fn(
    this: *mut TuningServices,
    gpu: *mut Gpu,
    supported: *mut AdlxBool,
) -> AdlxResult;
/// The `GetManual...Tuning` methods: an `IADLXInterface` to query the tuning
/// interface from.
pub type GetTuningFn = unsafe extern "system" fn(
    this: *mut TuningServices,
    gpu: *mut Gpu,
    tuning: *mut *mut Object<InterfaceVtbl>,
) -> AdlxResult;

/// `IADLXGPUTuningServices` (`IGPUTuning.h`).
#[repr(C)]
pub struct TuningServicesVtbl {
    pub base: InterfaceVtbl,
    pub get_gpu_tuning_changed_handling: Unused,
    pub is_at_factory: Unused,
    pub reset_to_factory:
        unsafe extern "system" fn(this: *mut TuningServices, gpu: *mut Gpu) -> AdlxResult,
    pub is_supported_auto_tuning: Unused,
    pub is_supported_preset_tuning: Unused,
    pub is_supported_manual_gfx_tuning: IsSupportedFn,
    pub is_supported_manual_vram_tuning: IsSupportedFn,
    pub is_supported_manual_fan_tuning: IsSupportedFn,
    pub is_supported_manual_power_tuning: IsSupportedFn,
    pub get_auto_tuning: Unused,
    pub get_preset_tuning: Unused,
    pub get_manual_gfx_tuning: GetTuningFn,
    pub get_manual_vram_tuning: GetTuningFn,
    pub get_manual_fan_tuning: GetTuningFn,
    pub get_manual_power_tuning: GetTuningFn,
}
pub type TuningServices = Object<TuningServicesVtbl>;
unsafe impl RefCounted for TuningServicesVtbl {}

/// A getter of an `ADLX_IntRange`.
pub type RangeFn<T> = unsafe extern "system" fn(this: *mut T, range: *mut IntRange) -> AdlxResult;
/// A getter of an `adlx_int`.
pub type GetIntFn<T> = unsafe extern "system" fn(this: *mut T, value: *mut i32) -> AdlxResult;
/// A setter of an `adlx_int`.
pub type SetIntFn<T> = unsafe extern "system" fn(this: *mut T, value: i32) -> AdlxResult;
/// A getter of an `adlx_bool`.
pub type GetBoolFn<T> = unsafe extern "system" fn(this: *mut T, value: *mut AdlxBool) -> AdlxResult;
/// A setter of an `adlx_bool`.
pub type SetBoolFn<T> = unsafe extern "system" fn(this: *mut T, value: AdlxBool) -> AdlxResult;
/// A getter of an `adlx_double`.
pub type GetDoubleFn<T> = unsafe extern "system" fn(this: *mut T, value: *mut f64) -> AdlxResult;

/// `IADLXManualPowerTuning` (`IGPUManualPowerTuning.h`). The limit is in percent.
#[repr(C)]
pub struct PowerTuningVtbl {
    pub base: InterfaceVtbl,
    pub get_power_limit_range: RangeFn<PowerTuning>,
    pub get_power_limit: GetIntFn<PowerTuning>,
    pub set_power_limit: SetIntFn<PowerTuning>,
    pub is_supported_tdc_limit: GetBoolFn<PowerTuning>,
    pub get_tdc_limit_range: RangeFn<PowerTuning>,
    pub get_tdc_limit: GetIntFn<PowerTuning>,
    pub set_tdc_limit: SetIntFn<PowerTuning>,
}
pub type PowerTuning = Object<PowerTuningVtbl>;
unsafe impl RefCounted for PowerTuningVtbl {}

/// `IADLXManualPowerTuning1`.
#[repr(C)]
pub struct PowerTuning1Vtbl {
    pub v0: PowerTuningVtbl,
    pub get_power_limit_default: GetIntFn<PowerTuning1>,
    pub get_tdc_limit_default: GetIntFn<PowerTuning1>,
}
pub type PowerTuning1 = Object<PowerTuning1Vtbl>;
unsafe impl RefCounted for PowerTuning1Vtbl {}

/// `IADLXManualGraphicsTuning2` (`IGPUManualGFXTuning.h`): Radeon RX 5000 and
/// newer. Frequencies in MHz.
#[repr(C)]
pub struct GfxTuning2Vtbl {
    pub base: InterfaceVtbl,
    pub get_gpu_min_frequency_range: RangeFn<GfxTuning2>,
    pub get_gpu_min_frequency: GetIntFn<GfxTuning2>,
    pub set_gpu_min_frequency: SetIntFn<GfxTuning2>,
    pub get_gpu_max_frequency_range: RangeFn<GfxTuning2>,
    pub get_gpu_max_frequency: GetIntFn<GfxTuning2>,
    pub set_gpu_max_frequency: SetIntFn<GfxTuning2>,
    /// In mV: the absolute maximum before RDNA 4 ("Navi 4"), an offset from it on.
    pub get_gpu_voltage_range: RangeFn<GfxTuning2>,
    pub get_gpu_voltage: GetIntFn<GfxTuning2>,
    pub set_gpu_voltage: SetIntFn<GfxTuning2>,
}
pub type GfxTuning2 = Object<GfxTuning2Vtbl>;
unsafe impl RefCounted for GfxTuning2Vtbl {}

/// `IADLXManualGraphicsTuning2_1`: the defaults.
#[repr(C)]
pub struct GfxTuning21Vtbl {
    pub v2: GfxTuning2Vtbl,
    pub get_gpu_min_frequency_default: GetIntFn<GfxTuning21>,
    pub get_gpu_max_frequency_default: GetIntFn<GfxTuning21>,
    pub get_gpu_voltage_default: GetIntFn<GfxTuning21>,
}
pub type GfxTuning21 = Object<GfxTuning21Vtbl>;
unsafe impl RefCounted for GfxTuning21Vtbl {}

/// `IADLXManualVRAMTuning2` (`IGPUManualVRAMTuning.h`). Frequencies in MHz.
#[repr(C)]
pub struct VramTuning2Vtbl {
    pub base: InterfaceVtbl,
    pub is_supported_memory_timing: Unused,
    pub get_supported_memory_timing_description_list: Unused,
    pub get_memory_timing_description: Unused,
    pub set_memory_timing_description: Unused,
    pub get_max_vram_frequency_range: RangeFn<VramTuning2>,
    pub get_max_vram_frequency: GetIntFn<VramTuning2>,
    pub set_max_vram_frequency: SetIntFn<VramTuning2>,
}
pub type VramTuning2 = Object<VramTuning2Vtbl>;
unsafe impl RefCounted for VramTuning2Vtbl {}

/// `IADLXManualVRAMTuning2_1`: the default.
#[repr(C)]
pub struct VramTuning21Vtbl {
    pub v2: VramTuning2Vtbl,
    pub get_max_vram_frequency_default: GetIntFn<VramTuning21>,
}
pub type VramTuning21 = Object<VramTuning21Vtbl>;
unsafe impl RefCounted for VramTuning21Vtbl {}

/// `IADLXManualFanTuning` (`IGPUManualFanTuning.h`). Fan speeds in rpm, the
/// acoustic limit in MHz. The fan curve (the tuning states) isn't used.
#[repr(C)]
pub struct FanTuningVtbl {
    pub base: InterfaceVtbl,
    pub get_fan_tuning_ranges: Unused,
    pub get_fan_tuning_states: Unused,
    pub get_empty_fan_tuning_states: Unused,
    pub is_valid_fan_tuning_states: Unused,
    pub set_fan_tuning_states: Unused,
    pub is_supported_zero_rpm: GetBoolFn<FanTuning>,
    pub get_zero_rpm_state: GetBoolFn<FanTuning>,
    pub set_zero_rpm_state: SetBoolFn<FanTuning>,
    pub is_supported_min_acoustic_limit: GetBoolFn<FanTuning>,
    pub get_min_acoustic_limit_range: RangeFn<FanTuning>,
    pub get_min_acoustic_limit: GetIntFn<FanTuning>,
    pub set_min_acoustic_limit: SetIntFn<FanTuning>,
    pub is_supported_min_fan_speed: GetBoolFn<FanTuning>,
    pub get_min_fan_speed_range: RangeFn<FanTuning>,
    pub get_min_fan_speed: GetIntFn<FanTuning>,
    pub set_min_fan_speed: SetIntFn<FanTuning>,
    pub is_supported_target_fan_speed: GetBoolFn<FanTuning>,
    pub get_target_fan_speed_range: RangeFn<FanTuning>,
    pub get_target_fan_speed: GetIntFn<FanTuning>,
    pub set_target_fan_speed: SetIntFn<FanTuning>,
}
pub type FanTuning = Object<FanTuningVtbl>;
unsafe impl RefCounted for FanTuningVtbl {}

/// `IADLXManualFanTuning1`: the defaults.
#[repr(C)]
pub struct FanTuning1Vtbl {
    pub v0: FanTuningVtbl,
    pub get_default_fan_tuning_states: Unused,
    pub get_min_acoustic_limit_default: GetIntFn<FanTuning1>,
    pub get_min_fan_speed_default: GetIntFn<FanTuning1>,
    pub get_target_fan_speed_default: GetIntFn<FanTuning1>,
    pub get_default_zero_rpm_state: GetBoolFn<FanTuning1>,
}
pub type FanTuning1 = Object<FanTuning1Vtbl>;
unsafe impl RefCounted for FanTuning1Vtbl {}

/// `IADLXPerformanceMonitoringServices` (`IPerformanceMonitoring.h`).
#[repr(C)]
pub struct PerfServicesVtbl {
    pub base: InterfaceVtbl,
    pub get_sampling_interval_range: Unused,
    pub set_sampling_interval: Unused,
    pub get_sampling_interval: Unused,
    pub get_max_performance_metrics_history_size_range: Unused,
    pub set_max_performance_metrics_history_size: Unused,
    pub get_max_performance_metrics_history_size: Unused,
    pub clear_performance_metrics_history: Unused,
    pub get_current_performance_metrics_history_size: Unused,
    pub start_performance_metrics_tracking: Unused,
    pub stop_performance_metrics_tracking: Unused,
    pub get_all_metrics_history: Unused,
    pub get_gpu_metrics_history: Unused,
    pub get_system_metrics_history: Unused,
    pub get_fps_history: Unused,
    pub get_current_all_metrics: Unused,
    pub get_current_gpu_metrics: unsafe extern "system" fn(
        this: *mut PerfServices,
        gpu: *mut Gpu,
        metrics: *mut *mut GpuMetrics,
    ) -> AdlxResult,
}
pub type PerfServices = Object<PerfServicesVtbl>;
unsafe impl RefCounted for PerfServicesVtbl {}

/// `IADLXGPUMetrics` (`IPerformanceMonitoring.h`).
#[repr(C)]
pub struct GpuMetricsVtbl {
    pub base: InterfaceVtbl,
    pub time_stamp: Unused,
    /// In percent.
    pub gpu_usage: GetDoubleFn<GpuMetrics>,
    pub gpu_clock_speed: GetIntFn<GpuMetrics>,
    pub gpu_vram_clock_speed: GetIntFn<GpuMetrics>,
    pub gpu_temperature: GetDoubleFn<GpuMetrics>,
    /// In °C, where the card has the sensor (`ADLX_NOT_SUPPORTED` otherwise).
    pub gpu_hotspot_temperature: GetDoubleFn<GpuMetrics>,
    pub gpu_power: GetDoubleFn<GpuMetrics>,
    pub gpu_total_board_power: GetDoubleFn<GpuMetrics>,
    /// In RPM.
    pub gpu_fan_speed: GetIntFn<GpuMetrics>,
    /// Dedicated memory in use, in MB.
    pub gpu_vram: GetIntFn<GpuMetrics>,
    /// In mV.
    pub gpu_voltage: GetIntFn<GpuMetrics>,
}
pub type GpuMetrics = Object<GpuMetricsVtbl>;
unsafe impl RefCounted for GpuMetricsVtbl {}

/// Interface ids for `QueryInterface`: the interface's name as a wide string.
pub mod iid {
    pub const MANUAL_POWER_TUNING: &str = "IADLXManualPowerTuning";
    pub const MANUAL_POWER_TUNING1: &str = "IADLXManualPowerTuning1";
    pub const MANUAL_GRAPHICS_TUNING2: &str = "IADLXManualGraphicsTuning2";
    pub const MANUAL_GRAPHICS_TUNING2_1: &str = "IADLXManualGraphicsTuning2_1";
    pub const MANUAL_VRAM_TUNING2: &str = "IADLXManualVRAMTuning2";
    pub const MANUAL_VRAM_TUNING2_1: &str = "IADLXManualVRAMTuning2_1";
    pub const MANUAL_FAN_TUNING: &str = "IADLXManualFanTuning";
    pub const MANUAL_FAN_TUNING1: &str = "IADLXManualFanTuning1";
    pub const GPU2: &str = "IADLXGPU2";

    /// A NUL-terminated UTF-16 copy of `name` (`wchar_t` is 16 bits on Windows).
    pub fn wide(name: &str) -> Vec<u16> {
        name.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    /// The slot number of a method: its offset over the pointer size.
    macro_rules! slot {
        ($t:ty, $($f:tt).+) => {
            offset_of!($t, $($f).+) / size_of::<usize>()
        };
    }

    /// Each method Candela calls sits in the slot the C headers give it (counted
    /// from 0, `Acquire`/`Release`/`QueryInterface` first where the interface is
    /// reference counted).
    #[test]
    fn methods_sit_in_the_headers_slots() {
        assert_eq!(slot!(InterfaceVtbl, release), 1);
        assert_eq!(slot!(InterfaceVtbl, query_interface), 2);
        // IADLXSystem: GetHybridGraphicsType, GetGPUs, QueryInterface, ...
        assert_eq!(slot!(SystemVtbl, get_gpus), 1);
        assert_eq!(slot!(SystemVtbl, get_gpu_tuning_services), 8);
        assert_eq!(slot!(SystemVtbl, get_performance_monitoring_services), 9);
        assert_eq!(slot!(GpuVtbl, name), 7);
        assert_eq!(slot!(GpuVtbl, pnp_string), 9);
        assert_eq!(slot!(GpuVtbl, unique_id), 18);
        assert_eq!(slot!(Gpu2Vtbl, amd_software_version), 31);
        assert_eq!(slot!(Gpu2Vtbl, driver_version), 32);
        assert_eq!(slot!(GpuListVtbl, begin), 5);
        assert_eq!(slot!(GpuListVtbl, end), 6);
        assert_eq!(slot!(GpuListVtbl, at_gpu_list), 11);
        assert_eq!(slot!(TuningServicesVtbl, reset_to_factory), 5);
        assert_eq!(slot!(TuningServicesVtbl, is_supported_manual_gfx_tuning), 8);
        assert_eq!(
            slot!(TuningServicesVtbl, is_supported_manual_vram_tuning),
            9
        );
        assert_eq!(
            slot!(TuningServicesVtbl, is_supported_manual_power_tuning),
            11
        );
        assert_eq!(slot!(TuningServicesVtbl, get_manual_gfx_tuning), 14);
        assert_eq!(slot!(TuningServicesVtbl, get_manual_vram_tuning), 15);
        assert_eq!(slot!(TuningServicesVtbl, get_manual_power_tuning), 17);
        assert_eq!(slot!(TuningServicesVtbl, is_supported_manual_fan_tuning), 10);
        assert_eq!(slot!(TuningServicesVtbl, get_manual_fan_tuning), 16);
        assert_eq!(slot!(PowerTuningVtbl, is_supported_tdc_limit), 6);
        assert_eq!(slot!(PowerTuningVtbl, get_tdc_limit_range), 7);
        assert_eq!(slot!(PowerTuningVtbl, get_tdc_limit), 8);
        assert_eq!(slot!(PowerTuningVtbl, set_tdc_limit), 9);
        assert_eq!(slot!(PowerTuning1Vtbl, get_tdc_limit_default), 11);
        assert_eq!(slot!(GfxTuning2Vtbl, get_gpu_min_frequency_range), 3);
        assert_eq!(slot!(GfxTuning2Vtbl, get_gpu_min_frequency), 4);
        assert_eq!(slot!(GfxTuning2Vtbl, set_gpu_min_frequency), 5);
        assert_eq!(slot!(GfxTuning2Vtbl, get_gpu_voltage_range), 9);
        assert_eq!(slot!(GfxTuning2Vtbl, get_gpu_voltage), 10);
        assert_eq!(slot!(GfxTuning2Vtbl, set_gpu_voltage), 11);
        assert_eq!(slot!(GfxTuning21Vtbl, get_gpu_min_frequency_default), 12);
        assert_eq!(slot!(GfxTuning21Vtbl, get_gpu_voltage_default), 14);
        // IADLXManualFanTuning: GetFanTuningRanges ... SetFanTuningStates (3-7),
        // then zero RPM, acoustic limit, minimum and target fan speed.
        assert_eq!(slot!(FanTuningVtbl, is_supported_zero_rpm), 8);
        assert_eq!(slot!(FanTuningVtbl, get_zero_rpm_state), 9);
        assert_eq!(slot!(FanTuningVtbl, set_zero_rpm_state), 10);
        assert_eq!(slot!(FanTuningVtbl, is_supported_min_acoustic_limit), 11);
        assert_eq!(slot!(FanTuningVtbl, set_min_acoustic_limit), 14);
        assert_eq!(slot!(FanTuningVtbl, is_supported_min_fan_speed), 15);
        assert_eq!(slot!(FanTuningVtbl, set_min_fan_speed), 18);
        assert_eq!(slot!(FanTuningVtbl, is_supported_target_fan_speed), 19);
        assert_eq!(slot!(FanTuningVtbl, get_target_fan_speed_range), 20);
        assert_eq!(slot!(FanTuningVtbl, get_target_fan_speed), 21);
        assert_eq!(slot!(FanTuningVtbl, set_target_fan_speed), 22);
        assert_eq!(slot!(FanTuning1Vtbl, get_min_acoustic_limit_default), 24);
        assert_eq!(slot!(FanTuning1Vtbl, get_min_fan_speed_default), 25);
        assert_eq!(slot!(FanTuning1Vtbl, get_target_fan_speed_default), 26);
        assert_eq!(slot!(FanTuning1Vtbl, get_default_zero_rpm_state), 27);
        assert_eq!(slot!(PowerTuningVtbl, get_power_limit_range), 3);
        assert_eq!(slot!(PowerTuningVtbl, get_power_limit), 4);
        assert_eq!(slot!(PowerTuningVtbl, set_power_limit), 5);
        assert_eq!(slot!(PowerTuning1Vtbl, get_power_limit_default), 10);
        assert_eq!(slot!(GfxTuning2Vtbl, get_gpu_max_frequency_range), 6);
        assert_eq!(slot!(GfxTuning2Vtbl, get_gpu_max_frequency), 7);
        assert_eq!(slot!(GfxTuning2Vtbl, set_gpu_max_frequency), 8);
        assert_eq!(slot!(GfxTuning21Vtbl, get_gpu_max_frequency_default), 13);
        assert_eq!(slot!(VramTuning2Vtbl, get_max_vram_frequency_range), 7);
        assert_eq!(slot!(VramTuning2Vtbl, get_max_vram_frequency), 8);
        assert_eq!(slot!(VramTuning2Vtbl, set_max_vram_frequency), 9);
        assert_eq!(slot!(VramTuning21Vtbl, get_max_vram_frequency_default), 10);
        assert_eq!(slot!(PerfServicesVtbl, get_current_gpu_metrics), 18);
        assert_eq!(slot!(GpuMetricsVtbl, gpu_clock_speed), 5);
        assert_eq!(slot!(GpuMetricsVtbl, gpu_vram_clock_speed), 6);
        assert_eq!(slot!(GpuMetricsVtbl, gpu_temperature), 7);
        // IPerformanceMonitoring.h: GPUTemperature, GPUHotspotTemperature, GPUPower.
        assert_eq!(slot!(GpuMetricsVtbl, gpu_hotspot_temperature), 8);
        assert_eq!(slot!(GpuMetricsVtbl, gpu_power), 9);
        assert_eq!(slot!(GpuMetricsVtbl, gpu_total_board_power), 10);
        assert_eq!(slot!(GpuMetricsVtbl, gpu_fan_speed), 11);
        // GPUUsage, GPUVRAM (MB) and GPUVoltage (mV).
        assert_eq!(slot!(GpuMetricsVtbl, gpu_usage), 4);
        assert_eq!(slot!(GpuMetricsVtbl, gpu_vram), 12);
        assert_eq!(slot!(GpuMetricsVtbl, gpu_voltage), 13);
    }

    #[test]
    fn plain_data_matches_the_headers() {
        assert_eq!(size_of::<IntRange>(), 12);
        assert_eq!(size_of::<Object<InterfaceVtbl>>(), size_of::<usize>());
        assert_eq!(ADLX_FULL_VERSION, 0x0002_0000_0000_007d);
        assert_eq!(
            iid::wide("IADLXGPU2"),
            "IADLXGPU2\0".encode_utf16().collect::<Vec<_>>()
        );
        assert!(succeeded(ADLX_ALREADY_INITIALIZED) && !succeeded(ADLX_NOT_SUPPORTED));
    }
}
