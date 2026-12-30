//! The ADLX calls (Windows only). See the module above for the chain of
//! interfaces, and `ffi.rs` for their layouts.

use super::ffi::{
    self, ADLX_FULL_VERSION, AdlxBool, AdlxResult, FanTuning1Vtbl, FanTuningVtbl, GetBoolFn,
    GetIntFn, GetTuningFn, GfxTuning2Vtbl, GfxTuning21Vtbl, Gpu2Vtbl, GpuListVtbl,
    GpuMetricsVtbl, GpuVtbl, Initialize2Fn, InitializeFn, IntRange, InterfaceVtbl, IsSupportedFn,
    Object, PerfServicesVtbl, PowerTuning1Vtbl, PowerTuningVtbl, QueryFullVersionFn, RangeFn,
    RefCounted, SetBoolFn, SetIntFn, System, TerminateFn, TuningServicesVtbl, VramTuning2Vtbl,
    VramTuning21Vtbl, iid, succeeded,
};
use super::{
    adl_adapter, as_offset, cap_voltage, check_voltage, gpu_id, int_control, power_range, read_text,
    result_name, toggle_control, voltage_ceiling, write_error,
};
use crate::backend::{GpuBackend, WriteError};
use crate::model::{CardBases, Control, GpuReading, Live, Setting, Unit, Vendor};
use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{NonNull, null_mut};
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

#[cfg(target_pointer_width = "64")]
const DLL: &str = "amdadlx64.dll";
#[cfg(not(target_pointer_width = "64"))]
const DLL: &str = "amdadlx32.dll";

/// No PC has more GPUs than this; a list claiming more is not believed.
const MAX_GPUS: u32 = 64;

/// ADL's shared context and its GPUs as (adapter index, PnP id).
type Adl = (std::sync::Arc<candela_smbus::adl::win::Api>, Vec<(i32, String)>);

/// A loaded DLL, freed on drop.
struct Library(HMODULE);

impl Library {
    /// Loads `path` (absolute); the DLLs it needs come from its own folder and
    /// System32 only.
    fn load(path: &Path) -> std::io::Result<Self> {
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: a NUL-terminated absolute path that outlives the call.
        let h = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if h.is_null() {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(Self(h))
        }
    }

    /// An exported function.
    ///
    /// # Safety
    /// `T` must be a function pointer type matching the export's real signature.
    unsafe fn function<T: Copy>(&self, name: &CStr) -> Option<T> {
        // SAFETY: a valid module and a NUL-terminated name.
        let f = unsafe { GetProcAddress(self.0, name.as_ptr().cast()) }?;
        assert_eq!(
            size_of::<T>(),
            size_of_val(&f),
            "not a function pointer type"
        );
        // SAFETY: the caller names the real signature; both are function pointers.
        Some(unsafe { std::mem::transmute_copy(&f) })
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: loaded by `load`, freed once.
        unsafe { FreeLibrary(self.0) };
    }
}

/// A reference to a reference-counted ADLX object, released on drop.
struct Ref<V: RefCounted>(NonNull<Object<V>>);

impl<V: RefCounted> Ref<V> {
    /// Takes over a reference ADLX handed out; `None` for null.
    ///
    /// # Safety
    /// `p` must be null or an object of interface `V` whose reference the caller owns.
    unsafe fn from_raw(p: *mut Object<V>) -> Option<Self> {
        NonNull::new(p).map(Self)
    }

    fn ptr(&self) -> *mut Object<V> {
        self.0.as_ptr()
    }

    fn vtbl(&self) -> &V {
        // SAFETY: a live object points to its method table, which ADLX keeps.
        unsafe { &*(*self.ptr()).vtbl }
    }

    fn base(&self) -> &InterfaceVtbl {
        // SAFETY: `RefCounted` tables begin with `InterfaceVtbl`.
        unsafe { &*((*self.ptr()).vtbl as *const InterfaceVtbl) }
    }

    /// The object's extension interface `W` named `name`; `None` when the driver
    /// doesn't have it.
    fn query<W: RefCounted>(&self, name: &str) -> Option<Ref<W>> {
        let iid = iid::wide(name);
        let mut out: *mut c_void = null_mut();
        // SAFETY: a live object, a NUL-terminated id and an out pointer.
        let r = unsafe { (self.base().query_interface)(self.ptr().cast(), iid.as_ptr(), &mut out) };
        if !succeeded(r) {
            return None;
        }
        // SAFETY: on success ADLX hands over a reference to interface `name`.
        unsafe { Ref::from_raw(out.cast()) }
    }

    fn get_int(&self, f: GetIntFn<Object<V>>) -> Result<i32, AdlxResult> {
        let mut v = 0;
        // SAFETY: a getter of this interface writing one `adlx_int`.
        let r = unsafe { f(self.ptr(), &mut v) };
        if succeeded(r) { Ok(v) } else { Err(r) }
    }

    fn get_range(&self, f: RangeFn<Object<V>>) -> Result<IntRange, AdlxResult> {
        let mut v = IntRange::default();
        // SAFETY: a getter of this interface writing one `ADLX_IntRange`.
        let r = unsafe { f(self.ptr(), &mut v) };
        if succeeded(r) { Ok(v) } else { Err(r) }
    }

    fn set_int(&self, f: SetIntFn<Object<V>>, value: i32) -> Result<(), AdlxResult> {
        // SAFETY: a setter of this interface taking one `adlx_int`.
        let r = unsafe { f(self.ptr(), value) };
        if succeeded(r) { Ok(()) } else { Err(r) }
    }

    fn get_bool(&self, f: GetBoolFn<Object<V>>) -> Result<bool, AdlxResult> {
        let mut v: AdlxBool = 0;
        // SAFETY: a getter of this interface writing one `adlx_bool`.
        let r = unsafe { f(self.ptr(), &mut v) };
        if succeeded(r) { Ok(v != 0) } else { Err(r) }
    }

    fn set_bool(&self, f: SetBoolFn<Object<V>>, value: bool) -> Result<(), AdlxResult> {
        // SAFETY: a setter of this interface taking one `adlx_bool`.
        let r = unsafe { f(self.ptr(), AdlxBool::from(value)) };
        if succeeded(r) { Ok(()) } else { Err(r) }
    }

    /// Whether an optional part of this interface is there (`IsSupported...`).
    fn supports(&self, f: GetBoolFn<Object<V>>) -> Result<(), String> {
        match self.get_bool(f) {
            Ok(true) => Ok(()),
            Ok(false) => Err("This card doesn't offer it".into()),
            Err(r) => Err(read_text(r)),
        }
    }

    fn get_double(&self, f: ffi::GetDoubleFn<Object<V>>) -> Result<f64, AdlxResult> {
        let mut v = 0.0;
        // SAFETY: a getter of this interface writing one `adlx_double`.
        let r = unsafe { f(self.ptr(), &mut v) };
        if succeeded(r) { Ok(v) } else { Err(r) }
    }

    /// A string getter; ADLX keeps the string while the object lives.
    fn get_string(
        &self,
        f: unsafe extern "system" fn(*mut Object<V>, *mut *const c_char) -> AdlxResult,
    ) -> Option<String> {
        let mut s: *const c_char = std::ptr::null();
        // SAFETY: a getter of this interface writing one string pointer.
        let r = unsafe { f(self.ptr(), &mut s) };
        if !succeeded(r) || s.is_null() {
            return None;
        }
        // SAFETY: a NUL-terminated string owned by the live object.
        let text = unsafe { CStr::from_ptr(s) }
            .to_string_lossy()
            .trim()
            .to_string();
        (!text.is_empty()).then_some(text)
    }
}

impl<V: RefCounted> Drop for Ref<V> {
    fn drop(&mut self) {
        // SAFETY: this reference is ours and released once.
        unsafe { (self.base().release)(self.ptr().cast()) };
    }
}

/// What `IADLXManualGraphicsTuning2` gives Candela for one GPU.
struct Gfx {
    offset: Control,
    /// The default maximum frequency the offset counts from.
    base: Option<i32>,
    min: Control,
    voltage: Control,
    /// The driver's default core voltage (`...2_1`), raw: the ceiling.
    voltage_default: Option<i32>,
}

pub(crate) struct AdlxBackend {
    /// ADLX's own object, valid until `ADLXTerminate`.
    system: NonNull<System>,
    tuning: Option<Ref<TuningServicesVtbl>>,
    perf: Option<Ref<PerfServicesVtbl>>,
    /// The driver default each clock offset counts from, by GPU id and setting,
    /// from the latest reading (see `as_offset`).
    bases: HashMap<(String, Setting), i32>,
    /// The highest core voltage Candela writes, by GPU id, from the latest
    /// reading (see `voltage_ceiling`).
    voltage_ceilings: HashMap<String, i32>,
    /// AMD's ADL (the process's shared context) with its GPUs as (adapter index,
    /// PnP id), for the memory temperature; `None` where ADL isn't usable.
    adl: Option<Adl>,
    /// The adapters whose driver said that they have no PMLog: not asked again.
    without_pmlog: std::cell::RefCell<candela_smbus::adl::WithoutPmlog>,
    terminate: TerminateFn,
    /// Freed last, after `ADLXTerminate` (fields drop after `Drop::drop`).
    _library: Library,
}

// SAFETY: ADLX documents no thread affinity for its objects (its own event
// callbacks hand them across threads), and the GPU service never calls two of
// the backend's methods at once.
unsafe impl Send for AdlxBackend {}

impl Drop for AdlxBackend {
    fn drop(&mut self) {
        // Every reference goes back before ADLXTerminate, which otherwise reports
        // orphan objects.
        self.tuning = None;
        self.perf = None;
        // SAFETY: ADLX was initialised by `open`; terminated once.
        let r = unsafe { (self.terminate)() };
        if !succeeded(r) {
            tracing::debug!("ADLXTerminate: {}", result_name(r));
        }
    }
}

impl AdlxBackend {
    /// Loads `amdadlx64.dll` by full path from System32 and initialises ADLX.
    /// `Err` says why there are no AMD GPUs to tune.
    pub(crate) fn open() -> Result<Self, String> {
        let path =
            crate::platform::system32(DLL).ok_or("AMD: Windows' system folder wasn't found")?;
        if !path.is_file() {
            return Err("AMD: no AMD driver found".into());
        }
        let library =
            Library::load(&path).map_err(|e| format!("AMD: {DLL} couldn't be loaded: {e}"))?;
        // SAFETY: the signatures of ADLX.h.
        let (query_version, init2, init, terminate) = unsafe {
            (
                library.function::<QueryFullVersionFn>(c"ADLXQueryFullVersion"),
                library.function::<Initialize2Fn>(c"ADLXInitialize2"),
                library.function::<InitializeFn>(c"ADLXInitialize"),
                library.function::<TerminateFn>(c"ADLXTerminate"),
            )
        };
        let terminate = terminate.ok_or_else(|| format!("AMD: {DLL} has no ADLXTerminate"))?;
        // Ask for the older of the driver's ADLX and the headers Candela was
        // written against: interfaces never change, newer ones are queried for.
        let mut version = ADLX_FULL_VERSION;
        if let Some(f) = query_version {
            let mut theirs = 0u64;
            // SAFETY: writes one u64.
            if succeeded(unsafe { f(&mut theirs) }) && theirs != 0 {
                version = version.min(theirs);
            }
        }
        let mut system: *mut System = null_mut();
        // AMD's own helper (ADLXHelper.c) prefers ADLXInitialize2 where the DLL has it.
        let r = match (init2, init) {
            (Some(f), _) => {
                let mut mapping: *mut c_void = null_mut();
                // SAFETY: out pointers for the system and the ADL mapping (ADLX keeps both).
                unsafe { f(version, &mut system, &mut mapping) }
            }
            (None, Some(f)) => {
                // SAFETY: an out pointer for the system.
                unsafe { f(version, &mut system) }
            }
            (None, None) => return Err(format!("AMD: {DLL} has no ADLXInitialize")),
        };
        if !succeeded(r) {
            return Err(format!("AMD: ADLX didn't start ({})", result_name(r)));
        }
        let Some(system) = NonNull::new(system) else {
            // SAFETY: it did initialise.
            unsafe { terminate() };
            return Err("AMD: ADLX started without a system object".into());
        };
        // From here on, dropping the backend terminates ADLX.
        let mut backend = Self {
            system,
            tuning: None,
            perf: None,
            bases: HashMap::new(),
            voltage_ceilings: HashMap::new(),
            adl: None,
            without_pmlog: Default::default(),
            terminate,
            _library: library,
        };
        // SAFETY: the system object and its table live until ADLXTerminate.
        let vtbl: &ffi::SystemVtbl = unsafe { &*(*system.as_ptr()).vtbl };
        let mut tuning = null_mut();
        // SAFETY: the system object and an out pointer.
        let r = unsafe { (vtbl.get_gpu_tuning_services)(system.as_ptr(), &mut tuning) };
        if !succeeded(r) {
            return Err(format!(
                "AMD: ADLX offers no GPU tuning here ({})",
                result_name(r)
            ));
        }
        // SAFETY: on success ADLX hands over a reference.
        backend.tuning = unsafe { Ref::from_raw(tuning) };
        let mut perf = null_mut();
        // SAFETY: the system object and an out pointer.
        let r = unsafe { (vtbl.get_performance_monitoring_services)(system.as_ptr(), &mut perf) };
        if succeeded(r) {
            // SAFETY: on success ADLX hands over a reference.
            backend.perf = unsafe { Ref::from_raw(perf) };
        }
        if backend.tuning.is_none() {
            return Err("AMD: ADLX offers no GPU tuning here".into());
        }
        if backend.gpus().is_empty() {
            return Err("AMD: ADLX finds no AMD GPU".into());
        }
        backend.adl = candela_smbus::adl::win::Api::shared()
            .and_then(|api| {
                let gpus = api.gpus()?.into_iter().map(|g| (g.index, g.pnp)).collect();
                Ok((api, gpus))
            })
            .map_err(|e| tracing::debug!("AMD: no ADL for the memory temperature: {e}"))
            .ok();
        Ok(backend)
    }

    fn system_vtbl(&self) -> &ffi::SystemVtbl {
        // SAFETY: the system object and its table live until ADLXTerminate, which
        // only `drop` calls.
        unsafe { &*(*self.system.as_ptr()).vtbl }
    }

    fn tuning(&self) -> &Ref<TuningServicesVtbl> {
        self.tuning.as_ref().expect("set by open")
    }

    /// Every AMD GPU ADLX sees, as references of their own.
    fn gpus(&self) -> Vec<Ref<GpuVtbl>> {
        let mut list = null_mut();
        // SAFETY: the system object and an out pointer.
        let r = unsafe { (self.system_vtbl().get_gpus)(self.system.as_ptr(), &mut list) };
        if !succeeded(r) {
            return Vec::new();
        }
        // SAFETY: on success ADLX hands over a reference to the list.
        let Some(list) = (unsafe { Ref::<GpuListVtbl>::from_raw(list) }) else {
            return Vec::new();
        };
        // SAFETY: methods of a live list.
        let (begin, end) = unsafe {
            (
                (list.vtbl().begin)(list.ptr()),
                (list.vtbl().end)(list.ptr()),
            )
        };
        let mut out = Vec::new();
        for i in begin..end.min(begin.saturating_add(MAX_GPUS)) {
            let mut gpu = null_mut();
            // SAFETY: an index within the list and an out pointer.
            let r = unsafe { (list.vtbl().at_gpu_list)(list.ptr(), i, &mut gpu) };
            // SAFETY: on success ADLX hands over a reference to the GPU, which
            // outlives the list's.
            if succeeded(r)
                && let Some(g) = unsafe { Ref::from_raw(gpu) }
            {
                out.push(g);
            }
        }
        out
    }

    fn id_of(gpu: &Ref<GpuVtbl>) -> Option<String> {
        let pnp = gpu.get_string(gpu.vtbl().pnp_string);
        gpu_id(pnp.as_deref(), gpu.get_int(gpu.vtbl().unique_id).ok())
    }

    fn find(&self, id: &str) -> Result<Ref<GpuVtbl>, WriteError> {
        self.gpus()
            .into_iter()
            .find(|g| Self::id_of(g).as_deref() == Some(id))
            .ok_or_else(|| WriteError::NotFound("the GPU isn't there any more".into()))
    }

    fn is_supported(&self, f: IsSupportedFn, gpu: &Ref<GpuVtbl>) -> Result<bool, AdlxResult> {
        let mut s: AdlxBool = 0;
        // SAFETY: a method of the tuning services with a live GPU and an out pointer.
        let r = unsafe { f(self.tuning().ptr(), gpu.ptr(), &mut s) };
        if succeeded(r) { Ok(s != 0) } else { Err(r) }
    }

    /// One of the `GetManual...Tuning` interfaces, to query the real one from.
    fn tuning_of(
        &self,
        f: GetTuningFn,
        gpu: &Ref<GpuVtbl>,
    ) -> Result<Ref<InterfaceVtbl>, AdlxResult> {
        let mut out = null_mut();
        // SAFETY: a method of the tuning services with a live GPU and an out pointer.
        let r = unsafe { f(self.tuning().ptr(), gpu.ptr(), &mut out) };
        if !succeeded(r) {
            return Err(r);
        }
        // SAFETY: on success ADLX hands over a reference.
        unsafe { Ref::from_raw(out) }.ok_or(ffi::ADLX_FAIL)
    }

    /// The tuning interface for one kind of tuning, if the GPU supports it.
    fn supported_tuning(
        &self,
        supported: IsSupportedFn,
        get: GetTuningFn,
        gpu: &Ref<GpuVtbl>,
    ) -> Result<Ref<InterfaceVtbl>, String> {
        match self.is_supported(supported, gpu) {
            Ok(true) => self.tuning_of(get, gpu).map_err(read_text),
            Ok(false) => Err("This card doesn't offer it".into()),
            Err(r) => Err(read_text(r)),
        }
    }

    /// The power limit and the current limit (TDC).
    fn power(&self, gpu: &Ref<GpuVtbl>) -> (Control, Control) {
        let t = self.tuning().vtbl();
        let iface = match self.supported_tuning(
            t.is_supported_manual_power_tuning,
            t.get_manual_power_tuning,
            gpu,
        ) {
            Ok(i) => i,
            Err(why) => {
                return (
                    Control::unsupported(Unit::Percent, why.clone()),
                    Control::unsupported(Unit::Percent, why),
                );
            }
        };
        let Some(power) = iface.query::<PowerTuningVtbl>(iid::MANUAL_POWER_TUNING) else {
            let why = "This AMD driver has no manual power tuning";
            return (
                Control::unsupported(Unit::Percent, why),
                Control::unsupported(Unit::Percent, why),
            );
        };
        let p1 = iface.query::<PowerTuning1Vtbl>(iid::MANUAL_POWER_TUNING1);
        let v = power.vtbl();
        let limit = match (
            power.get_range(v.get_power_limit_range),
            power.get_int(v.get_power_limit),
        ) {
            (Ok(r), Ok(c)) => {
                let default = p1
                    .as_ref()
                    .and_then(|p1| p1.get_int(p1.vtbl().get_power_limit_default).ok());
                Control::Supported {
                    unit: Unit::Percent,
                    range: power_range(c, r, default),
                }
            }
            (Err(e), _) | (_, Err(e)) => Control::unsupported(Unit::Percent, read_text(e)),
        };
        let tdc = match power.supports(v.is_supported_tdc_limit) {
            Ok(()) => {
                let default = p1
                    .as_ref()
                    .and_then(|p1| p1.get_int(p1.vtbl().get_tdc_limit_default).ok());
                int_control(
                    Unit::Percent,
                    power.get_range(v.get_tdc_limit_range),
                    power.get_int(v.get_tdc_limit),
                    default,
                )
            }
            Err(why) => Control::unsupported(Unit::Percent, why),
        };
        (limit, tdc)
    }

    /// The core clock offset with the maximum frequency it counts from, the
    /// minimum core clock and the core voltage.
    fn gfx(&self, gpu: &Ref<GpuVtbl>) -> Gfx {
        let unsupported = |why: &str| Gfx {
            offset: Control::unsupported(Unit::Mhz, why),
            base: None,
            min: Control::unsupported(Unit::Mhz, why),
            voltage: Control::unsupported(Unit::Millivolt, why),
            voltage_default: None,
        };
        let t = self.tuning().vtbl();
        let iface = match self.supported_tuning(
            t.is_supported_manual_gfx_tuning,
            t.get_manual_gfx_tuning,
            gpu,
        ) {
            Ok(i) => i,
            Err(why) => return unsupported(&why),
        };
        let Some(gfx) = iface.query::<GfxTuning2Vtbl>(iid::MANUAL_GRAPHICS_TUNING2) else {
            return unsupported(
                "Candela changes AMD core clocks on Radeon RX 5000 and newer; this card tunes by states",
            );
        };
        let g21 = iface.query::<GfxTuning21Vtbl>(iid::MANUAL_GRAPHICS_TUNING2_1);
        let default = |f: fn(&GfxTuning21Vtbl) -> GetIntFn<ffi::GfxTuning21>| {
            g21.as_ref().and_then(|g| g.get_int(f(g.vtbl())).ok())
        };
        let v = gfx.vtbl();
        let (offset, base) = match (
            gfx.get_range(v.get_gpu_max_frequency_range),
            gfx.get_int(v.get_gpu_max_frequency),
        ) {
            (Ok(range), Ok(current)) => {
                match as_offset(current, range, default(|t| t.get_gpu_max_frequency_default)) {
                    Ok((range, base)) => (
                        Control::Supported {
                            unit: Unit::Mhz,
                            range,
                        },
                        Some(base),
                    ),
                    Err(why) => (Control::unsupported(Unit::Mhz, why), None),
                }
            }
            (Err(e), _) | (_, Err(e)) => (Control::unsupported(Unit::Mhz, read_text(e)), None),
        };
        Gfx {
            offset,
            base,
            min: int_control(
                Unit::Mhz,
                gfx.get_range(v.get_gpu_min_frequency_range),
                gfx.get_int(v.get_gpu_min_frequency),
                default(|t| t.get_gpu_min_frequency_default),
            ),
            voltage: int_control(
                Unit::Millivolt,
                gfx.get_range(v.get_gpu_voltage_range),
                gfx.get_int(v.get_gpu_voltage),
                default(|t| t.get_gpu_voltage_default),
            ),
            voltage_default: default(|t| t.get_gpu_voltage_default),
        }
    }

    /// Zero RPM, the minimum acoustic limit, and the minimum and target fan speed.
    fn fans(&self, gpu: &Ref<GpuVtbl>) -> [(Setting, Control); 4] {
        let settings = [
            (Setting::ZeroRpm, Unit::Toggle),
            (Setting::FanMin, Unit::Rpm),
            (Setting::FanTarget, Unit::Rpm),
            (Setting::AcousticLimit, Unit::Mhz),
        ];
        let t = self.tuning().vtbl();
        let iface = self
            .supported_tuning(
                t.is_supported_manual_fan_tuning,
                t.get_manual_fan_tuning,
                gpu,
            )
            .and_then(|i| {
                i.query::<FanTuningVtbl>(iid::MANUAL_FAN_TUNING)
                    .map(|f| (f, i.query::<FanTuning1Vtbl>(iid::MANUAL_FAN_TUNING1)))
                    .ok_or_else(|| "This AMD driver has no manual fan tuning".to_string())
            });
        let (fan, f1) = match iface {
            Ok(x) => x,
            Err(why) => return settings.map(|(s, unit)| (s, Control::unsupported(unit, why.clone()))),
        };
        let v = fan.vtbl();
        let default = |f: fn(&FanTuning1Vtbl) -> GetIntFn<ffi::FanTuning1>| {
            f1.as_ref().and_then(|x| x.get_int(f(x.vtbl())).ok())
        };
        let zero_rpm = match fan.supports(v.is_supported_zero_rpm) {
            Ok(()) => toggle_control(
                fan.get_bool(v.get_zero_rpm_state),
                f1.as_ref()
                    .and_then(|x| x.get_bool(x.vtbl().get_default_zero_rpm_state).ok()),
            ),
            Err(why) => Control::unsupported(Unit::Toggle, why),
        };
        let value = |unit, supported, range, get, dflt| match fan.supports(supported) {
            Ok(()) => int_control(unit, fan.get_range(range), fan.get_int(get), dflt),
            Err(why) => Control::unsupported(unit, why),
        };
        [
            (Setting::ZeroRpm, zero_rpm),
            (
                Setting::FanMin,
                value(
                    Unit::Rpm,
                    v.is_supported_min_fan_speed,
                    v.get_min_fan_speed_range,
                    v.get_min_fan_speed,
                    default(|x| x.get_min_fan_speed_default),
                ),
            ),
            (
                Setting::FanTarget,
                value(
                    Unit::Rpm,
                    v.is_supported_target_fan_speed,
                    v.get_target_fan_speed_range,
                    v.get_target_fan_speed,
                    default(|x| x.get_target_fan_speed_default),
                ),
            ),
            (
                Setting::AcousticLimit,
                value(
                    Unit::Mhz,
                    v.is_supported_min_acoustic_limit,
                    v.get_min_acoustic_limit_range,
                    v.get_min_acoustic_limit,
                    default(|x| x.get_min_acoustic_limit_default),
                ),
            ),
        ]
    }

    /// The memory clock offset and the maximum frequency it counts from.
    fn mem_offset(&self, gpu: &Ref<GpuVtbl>) -> (Control, Option<i32>) {
        let unit = Unit::Mhz;
        let t = self.tuning().vtbl();
        let iface = match self.supported_tuning(
            t.is_supported_manual_vram_tuning,
            t.get_manual_vram_tuning,
            gpu,
        ) {
            Ok(i) => i,
            Err(why) => return (Control::unsupported(unit, why), None),
        };
        let Some(vram) = iface.query::<VramTuning2Vtbl>(iid::MANUAL_VRAM_TUNING2) else {
            return (
                Control::unsupported(
                    unit,
                    "Candela changes AMD memory clocks on Radeon RX 5000 and newer; this card tunes by states",
                ),
                None,
            );
        };
        let (range, current) = match (
            vram.get_range(vram.vtbl().get_max_vram_frequency_range),
            vram.get_int(vram.vtbl().get_max_vram_frequency),
        ) {
            (Ok(r), Ok(c)) => (r, c),
            (Err(e), _) | (_, Err(e)) => return (Control::unsupported(unit, read_text(e)), None),
        };
        let default = iface
            .query::<VramTuning21Vtbl>(iid::MANUAL_VRAM_TUNING2_1)
            .and_then(|v| v.get_int(v.vtbl().get_max_vram_frequency_default).ok());
        match as_offset(current, range, default) {
            Ok((range, base)) => (Control::Supported { unit, range }, Some(base)),
            Err(why) => (Control::unsupported(unit, why), None),
        }
    }

    fn live(&self, gpu: &Ref<GpuVtbl>) -> Live {
        let Some(perf) = &self.perf else {
            return Live::default();
        };
        let mut out = null_mut();
        // SAFETY: a method of the monitoring services with a live GPU and an out pointer.
        let r = unsafe { (perf.vtbl().get_current_gpu_metrics)(perf.ptr(), gpu.ptr(), &mut out) };
        if !succeeded(r) {
            return Live::default();
        }
        // SAFETY: on success ADLX hands over a reference.
        let Some(m) = (unsafe { Ref::<GpuMetricsVtbl>::from_raw(out) }) else {
            return Live::default();
        };
        let v = m.vtbl();
        let int =
            |f: GetIntFn<ffi::GpuMetrics>| m.get_int(f).ok().filter(|x| *x >= 0).map(f64::from);
        let double = |f: ffi::GetDoubleFn<ffi::GpuMetrics>| {
            m.get_double(f).ok().filter(|x| x.is_finite() && *x >= 0.0)
        };
        Live {
            // A resting card may read 0 MHz: not read, not a clock of 0.
            core_clock_mhz: int(v.gpu_clock_speed).filter(|mhz| *mhz > 0.0),
            mem_clock_mhz: int(v.gpu_vram_clock_speed).filter(|mhz| *mhz > 0.0),
            // Total board power where the card reports it, else the chip's.
            power_w: double(v.gpu_total_board_power)
                .filter(|p| *p > 0.0)
                .or_else(|| double(v.gpu_power)),
            temp_c: double(v.gpu_temperature),
            hotspot_c: double(v.gpu_hotspot_temperature).filter(|t| *t > 0.0),
            vram_temp_c: None,
            fan_percent: None,
            fan_rpm: int(v.gpu_fan_speed),
            load_pct: double(v.gpu_usage),
            vram_used_mb: int(v.gpu_vram),
            core_voltage_mv: int(v.gpu_voltage).filter(|mv| *mv > 0.0),
            ..Live::default()
        }
    }

    /// The live values with what ADL's PMLog adds: the memory, cache die and
    /// voltage regulator temperatures, the fan speed in percent, and the hot spot where ADLX has none (on Navi 31 and
    /// 32 the PMLog may have it only as the graphics die's).
    fn live_with_adl(&self, gpu: &Ref<GpuVtbl>) -> Live {
        let mut live = self.live(gpu);
        let Some((api, gpus)) = &self.adl else {
            return live;
        };
        let pnp = gpu.get_string(gpu.vtbl().pnp_string).unwrap_or_default();
        let Some(index) = adl_adapter(&pnp, gpus) else {
            return live;
        };
        if self.without_pmlog.borrow().has(index) {
            return live;
        }
        match api.pmlog(index) {
            Ok(out) => {
                let t = out.readings();
                live.vram_temp_c = t.vram_c;
                live.hotspot_c = live.hotspot_c.or(t.hotspot_c);
                live.mcd_hotspot_c = t.mcd_hotspot_c;
                live.vr_core_c = t.vr_core_c;
                live.vr_soc_c = t.vr_soc_c;
                live.vr_mem_c = t.vr_mem_c;
                live.fan_percent = live.fan_percent.or(t.fan_pct);
            }
            Err(e) if e.is_final() => {
                if self.without_pmlog.borrow_mut().note(index, e) {
                    tracing::info!("AMD: no memory temperature from ADL for adapter {index}: {e}");
                }
            }
            Err(e) => tracing::debug!("AMD: ADL PMLog: {e}"),
        }
        live
    }

    /// The video memory, its type and the PCI device id (from the PnP id), for
    /// the thermal map's chips (`crate::memory`). ADLX states no bus width.
    fn memory(&self, gpu: &Ref<GpuVtbl>) -> crate::memory::MemoryFacts {
        let mut mb = 0u32;
        // SAFETY: a getter of this interface writing one `adlx_uint`.
        let r = unsafe { (gpu.vtbl().total_vram)(gpu.ptr(), &mut mb) };
        crate::memory::MemoryFacts {
            bus_width_bits: None,
            vram_mb: (succeeded(r) && mb > 0).then_some(f64::from(mb)),
            memory_type: gpu.get_string(gpu.vtbl().vram_type),
            pci_id: gpu
                .get_string(gpu.vtbl().pnp_string)
                .and_then(|p| crate::memory::pnp_ids(&p)),
        }
    }

    fn read_gpu(&mut self, gpu: &Ref<GpuVtbl>) -> Option<GpuReading> {
        let id = Self::id_of(gpu)?;
        let name = gpu
            .get_string(gpu.vtbl().name)
            .unwrap_or_else(|| "AMD GPU".into());
        let driver_version = gpu.query::<Gpu2Vtbl>(iid::GPU2).and_then(|g2| {
            g2.get_string(g2.vtbl().amd_software_version)
                .or_else(|| g2.get_string(g2.vtbl().driver_version))
        });
        let (power_limit, tdc_limit) = self.power(gpu);
        let mut gfx = self.gfx(gpu);
        // Never more voltage than stock (description 11): the range ends at
        // the driver's default, or without one at the voltage read first.
        let ceiling = voltage_ceiling(
            &id,
            gfx.voltage_default,
            gfx.voltage.range().map(|r| r.current.round() as i32),
        );
        match ceiling {
            Some(c) if gfx.voltage.range().is_some() => {
                gfx.voltage = cap_voltage(gfx.voltage, c);
                self.voltage_ceilings.insert(id.clone(), c);
            }
            _ => {
                self.voltage_ceilings.remove(&id);
            }
        }
        let (core_offset, core_base) = (gfx.offset, gfx.base);
        let (mem_offset, mem_base) = self.mem_offset(gpu);
        let mut notes = vec![
            "AMD support is experimental: written from AMD's ADLX documentation, not yet tried on a real card.".to_string(),
            "The power limit is in percent of the card's own: 0 % is stock.".to_string(),
        ];
        if gfx.voltage.range().is_some_and(|r| r.min < 0.0) {
            notes.push("The core voltage is an offset from the card's own: below 0 is an undervolt.".to_string());
        }
        if let (None, Some(c), true) = (gfx.voltage_default, ceiling, gfx.voltage.range().is_some()) {
            notes.push(format!(
                "This AMD driver states no stock core voltage: Candela doesn't set it above {c}, the value read first since Candela started (AMD's factory reset brings the card's own back)."
            ));
        }
        for (setting, base) in [
            (Setting::CoreOffset, core_base),
            (Setting::MemOffset, mem_base),
        ] {
            let key = (id.clone(), setting);
            match base {
                Some(b) => {
                    if b > 0 {
                        notes.push(format!(
                            "The {} moves AMD's maximum {} clock, {b} MHz by default.",
                            setting.label(),
                            if setting == Setting::CoreOffset {
                                "core"
                            } else {
                                "memory"
                            }
                        ));
                    }
                    self.bases.insert(key, b);
                }
                None => {
                    self.bases.remove(&key);
                }
            }
        }
        Some(GpuReading {
            id,
            vendor: Vendor::Amd,
            backend: "adlx",
            name,
            driver_version,
            experimental: true,
            live: self.live_with_adl(gpu),
            power_limit,
            core_offset,
            mem_offset,
            extra: [
                (Setting::TdcLimit, tdc_limit),
                (Setting::Voltage, gfx.voltage),
                (Setting::CoreClockMin, gfx.min),
            ]
            .into_iter()
            .chain(self.fans(gpu))
            .collect(),
            writes_need_admin: false,
            factory_reset: true,
            notes,
            pci: None,
            memory: self.memory(gpu),
            bases: CardBases {
                hardware_id: gpu.get_string(gpu.vtbl().pnp_string),
                core_max_mhz: core_base.map(f64::from),
                mem_max_mhz: mem_base.map(f64::from),
                ..CardBases::default()
            },
        })
    }
}

impl GpuBackend for AdlxBackend {
    fn name(&self) -> &'static str {
        "ADLX"
    }

    fn read(&mut self) -> Vec<GpuReading> {
        self.bases.clear();
        self.voltage_ceilings.clear();
        let gpus = self.gpus();
        gpus.iter().filter_map(|g| self.read_gpu(g)).collect()
    }

    fn write(&mut self, id: &str, setting: Setting, value: f64) -> Result<(), WriteError> {
        let gpu = self.find(id)?;
        let value = value.round() as i32;
        let t = self.tuning().vtbl();
        let unsupported =
            || WriteError::Unsupported("this card or driver doesn't allow changing it".into());
        match setting {
            Setting::PowerLimit => {
                let iface = self
                    .tuning_of(t.get_manual_power_tuning, &gpu)
                    .map_err(write_error)?;
                let power = iface
                    .query::<PowerTuningVtbl>(iid::MANUAL_POWER_TUNING)
                    .ok_or_else(unsupported)?;
                power
                    .set_int(power.vtbl().set_power_limit, value)
                    .map_err(write_error)
            }
            Setting::CoreOffset => {
                let base = *self
                    .bases
                    .get(&(id.to_string(), setting))
                    .ok_or_else(unsupported)?;
                let iface = self
                    .tuning_of(t.get_manual_gfx_tuning, &gpu)
                    .map_err(write_error)?;
                let gfx = iface
                    .query::<GfxTuning2Vtbl>(iid::MANUAL_GRAPHICS_TUNING2)
                    .ok_or_else(unsupported)?;
                gfx.set_int(gfx.vtbl().set_gpu_max_frequency, base.saturating_add(value))
                    .map_err(write_error)
            }
            Setting::MemOffset => {
                let base = *self
                    .bases
                    .get(&(id.to_string(), setting))
                    .ok_or_else(unsupported)?;
                let iface = self
                    .tuning_of(t.get_manual_vram_tuning, &gpu)
                    .map_err(write_error)?;
                let vram = iface
                    .query::<VramTuning2Vtbl>(iid::MANUAL_VRAM_TUNING2)
                    .ok_or_else(unsupported)?;
                vram.set_int(
                    vram.vtbl().set_max_vram_frequency,
                    base.saturating_add(value),
                )
                .map_err(write_error)
            }
            Setting::TdcLimit => {
                let iface = self
                    .tuning_of(t.get_manual_power_tuning, &gpu)
                    .map_err(write_error)?;
                let power = iface
                    .query::<PowerTuningVtbl>(iid::MANUAL_POWER_TUNING)
                    .ok_or_else(unsupported)?;
                power
                    .set_int(power.vtbl().set_tdc_limit, value)
                    .map_err(write_error)
            }
            Setting::Voltage | Setting::CoreClockMin => {
                if setting == Setting::Voltage {
                    check_voltage(value, self.voltage_ceilings.get(id).copied())?;
                }
                let iface = self
                    .tuning_of(t.get_manual_gfx_tuning, &gpu)
                    .map_err(write_error)?;
                let gfx = iface
                    .query::<GfxTuning2Vtbl>(iid::MANUAL_GRAPHICS_TUNING2)
                    .ok_or_else(unsupported)?;
                let set = if setting == Setting::Voltage {
                    gfx.vtbl().set_gpu_voltage
                } else {
                    gfx.vtbl().set_gpu_min_frequency
                };
                gfx.set_int(set, value).map_err(write_error)
            }
            Setting::ZeroRpm | Setting::FanMin | Setting::FanTarget | Setting::AcousticLimit => {
                let iface = self
                    .tuning_of(t.get_manual_fan_tuning, &gpu)
                    .map_err(write_error)?;
                let fan = iface
                    .query::<FanTuningVtbl>(iid::MANUAL_FAN_TUNING)
                    .ok_or_else(unsupported)?;
                let v = fan.vtbl();
                match setting {
                    Setting::ZeroRpm => fan.set_bool(v.set_zero_rpm_state, value != 0),
                    Setting::FanMin => fan.set_int(v.set_min_fan_speed, value),
                    Setting::FanTarget => fan.set_int(v.set_target_fan_speed, value),
                    _ => fan.set_int(v.set_min_acoustic_limit, value),
                }
                .map_err(write_error)
            }
            Setting::CoreClockMax | Setting::TempTarget => Err(WriteError::Unsupported(format!(
                "AMD cards have no {} setting here",
                setting.label()
            ))),
        }
    }

    fn factory_reset(&mut self, id: &str) -> Result<(), WriteError> {
        let gpu = self.find(id)?;
        let tuning = self.tuning();
        // SAFETY: a method of the tuning services with a live GPU.
        let r = unsafe { (tuning.vtbl().reset_to_factory)(tuning.ptr(), gpu.ptr()) };
        if succeeded(r) {
            Ok(())
        } else {
            Err(write_error(r))
        }
    }
}
