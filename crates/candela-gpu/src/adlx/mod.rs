//! AMD GPUs through ADLX, AMD's SDK that comes with the driver (`amdadlx64.dll` in
//! System32). Experimental: written from the SDK's headers and documentation and
//! never run on a real card, so its changes are only allowed while experimental
//! drivers are on.
//!
//! The chain: `ADLXInitialize` → `IADLXSystem::GetGPUs` and
//! `GetGPUTuningServices` → `IADLXGPUTuningServices`, then per GPU:
//!
//! - power limit: `IsSupportedManualPowerTuning`, `GetManualPowerTuning` →
//!   `IADLXManualPowerTuning` (`GetPowerLimitRange`, `GetPowerLimit`,
//!   `SetPowerLimit`), in percent of the card's own limit; the default from
//!   `IADLXManualPowerTuning1` where the driver has it, else 0 %;
//! - core clock: `IsSupportedManualGFXTuning`, `GetManualGFXTuning` →
//!   `IADLXManualGraphicsTuning2` (Radeon RX 5000 and newer): the maximum
//!   frequency, which Candela shows as an offset from its driver default
//!   (`IADLXManualGraphicsTuning2_1`);
//! - memory clock: `IsSupportedManualVRAMTuning`, `GetManualVRAMTuning` →
//!   `IADLXManualVRAMTuning2`, the same way;
//! - current limit (TDC): `IADLXManualPowerTuning::IsSupportedTDCLimit` and its
//!   range, value and (`...Tuning1`) default, in percent; AMD's headers say no AMD
//!   program uses it yet;
//! - core voltage and minimum core clock: the rest of
//!   `IADLXManualGraphicsTuning2`, defaults from `...2_1`; the voltage is an
//!   absolute maximum in mV before RDNA 4 and an offset from RDNA 4 on. It is
//!   never written above the default, or where the driver states none above
//!   the voltage read first since Candela started (description 7.4, 11);
//! - fans: `IsSupportedManualFanTuning`, `GetManualFanTuning` →
//!   `IADLXManualFanTuning` (zero RPM, minimum acoustic limit, minimum and target
//!   fan speed; defaults from `...Tuning1`). AMD's fan curve isn't changed;
//! - AMD's own full reset: `ResetToFactory`;
//! - live values: `IADLXPerformanceMonitoringServices::GetCurrentGPUMetrics`,
//!   the hot spot temperature included (`GPUHotspotTemperature`). ADLX has no
//!   memory temperature: that, and the hot spot where ADLX lacks it, come from
//!   the PMLog of AMD's older ADL (`ADL2_New_QueryPMLogData_Get`), through the
//!   process's one ADL context in `candela-smbus`. Read only.
//! - memory: `IADLXGPU::TotalVRAM` and `VRAMType`, with the PCI device id from
//!   the PnP id, for the thermal map's chips (`crate::memory`).
//!
//! The pure parts (offsets, ids, error texts) are here and tested everywhere; the
//! calls themselves are in `backend.rs`, Windows only.

mod ffi;

#[cfg(windows)]
mod backend;
#[cfg(windows)]
pub(crate) use backend::AdlxBackend;

use crate::backend::WriteError;
use crate::model::{Control, Range, Unit};
use ffi::{AdlxResult, IntRange};

/// The name of an `ADLX_RESULT`, for messages.
#[cfg_attr(not(windows), allow(dead_code))]
fn result_name(r: AdlxResult) -> String {
    let name = match r {
        ffi::ADLX_OK => "ADLX_OK",
        ffi::ADLX_ALREADY_ENABLED => "ADLX_ALREADY_ENABLED",
        ffi::ADLX_ALREADY_INITIALIZED => "ADLX_ALREADY_INITIALIZED",
        ffi::ADLX_FAIL => "ADLX_FAIL",
        ffi::ADLX_INVALID_ARGS => "ADLX_INVALID_ARGS",
        ffi::ADLX_BAD_VER => "ADLX_BAD_VER",
        ffi::ADLX_UNKNOWN_INTERFACE => "ADLX_UNKNOWN_INTERFACE",
        ffi::ADLX_TERMINATED => "ADLX_TERMINATED",
        ffi::ADLX_ADL_INIT_ERROR => "ADLX_ADL_INIT_ERROR",
        ffi::ADLX_NOT_FOUND => "ADLX_NOT_FOUND",
        ffi::ADLX_INVALID_OBJECT => "ADLX_INVALID_OBJECT",
        ffi::ADLX_ORPHAN_OBJECTS => "ADLX_ORPHAN_OBJECTS",
        ffi::ADLX_NOT_SUPPORTED => "ADLX_NOT_SUPPORTED",
        ffi::ADLX_PENDING_OPERATION => "ADLX_PENDING_OPERATION",
        ffi::ADLX_GPU_INACTIVE => "ADLX_GPU_INACTIVE",
        ffi::ADLX_GPU_IN_USE => "ADLX_GPU_IN_USE",
        ffi::ADLX_TIMEOUT_OPERATION => "ADLX_TIMEOUT_OPERATION",
        ffi::ADLX_NOT_ACTIVE => "ADLX_NOT_ACTIVE",
        ffi::ADLX_RESET_NEEDED => "ADLX_RESET_NEEDED",
        other => return format!("ADLX result {other}"),
    };
    name.to_string()
}

/// Why a value can't be read, for the website.
#[cfg_attr(not(windows), allow(dead_code))]
fn read_text(r: AdlxResult) -> String {
    match r {
        ffi::ADLX_NOT_SUPPORTED => "This card or driver doesn't offer it".into(),
        ffi::ADLX_GPU_INACTIVE => "The GPU is asleep (it reports its values while in use)".into(),
        r => format!("The AMD driver answered {}", result_name(r)),
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn write_error(r: AdlxResult) -> WriteError {
    match r {
        ffi::ADLX_NOT_SUPPORTED => WriteError::Unsupported("this card or driver doesn't allow changing it".into()),
        ffi::ADLX_RESET_NEEDED => WriteError::Failed(
            "AMD's automatic tuning is on: reset AMD's tuning first (the factory reset), then change values".into(),
        ),
        ffi::ADLX_INVALID_ARGS => WriteError::Failed("the AMD driver didn't accept the value".into()),
        ffi::ADLX_GPU_INACTIVE => WriteError::Failed("the GPU is asleep: try again while it's in use".into()),
        ffi::ADLX_PENDING_OPERATION | ffi::ADLX_GPU_IN_USE | ffi::ADLX_TIMEOUT_OPERATION => {
            WriteError::Failed("the AMD driver is busy: try again".into())
        }
        ffi::ADLX_NOT_FOUND | ffi::ADLX_INVALID_OBJECT => WriteError::NotFound("the GPU isn't there any more".into()),
        r => WriteError::Failed(format!("the AMD driver answered {}", result_name(r))),
    }
}

/// FNV-1a: a hash that never changes between Rust versions, for ids that must
/// stay the same across restarts.
#[cfg_attr(not(windows), allow(dead_code))]
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// A GPU's id: from its Windows device instance (`PCI\VEN_1002&DEV_...\...`),
/// which stays the same while the card stays in its slot; else ADLX's unique id.
#[cfg_attr(not(windows), allow(dead_code))]
fn gpu_id(pnp: Option<&str>, unique_id: Option<i32>) -> Option<String> {
    match (pnp.map(str::trim).filter(|p| !p.is_empty()), unique_id) {
        (Some(p), _) => Some(format!(
            "adlx:{:016x}",
            fnv1a(p.to_ascii_uppercase().as_bytes())
        )),
        (None, Some(u)) => Some(format!("adlx:unique{u}")),
        (None, None) => None,
    }
}

/// The ADL adapter of the GPU ADLX names by `pnp`, among ADL's GPUs given as
/// (adapter index, PnP id): the one with the same PnP id, else the only one with
/// the same hardware ids (`PCI\VEN_...&DEV_...&SUBSYS_...&REV_..`, the part
/// before the instance). Two identical cards whose ids differ only in the
/// instance give `None` rather than the wrong card.
#[cfg_attr(not(windows), allow(dead_code))]
fn adl_adapter(pnp: &str, adl: &[(i32, String)]) -> Option<i32> {
    let norm = |p: &str| p.trim().to_ascii_uppercase();
    let hardware = |p: &str| {
        let p = norm(p);
        // `PCI\<hardware ids>\<instance>`
        let mut parts = p.splitn(3, '\\');
        let (bus, ids) = (parts.next()?, parts.next()?);
        (!ids.is_empty()).then(|| format!("{bus}\\{ids}"))
    };
    let want = norm(pnp);
    if want.is_empty() {
        return None;
    }
    if let Some((i, _)) = adl.iter().find(|(_, p)| norm(p) == want) {
        return Some(*i);
    }
    let want = hardware(pnp)?;
    let mut same = adl.iter().filter(|(_, p)| hardware(p).as_deref() == Some(want.as_str()));
    match (same.next(), same.next()) {
        (Some((i, _)), None) => Some(*i),
        _ => None,
    }
}

/// The power limit's range in percent. Without the driver's default (older
/// drivers), stock is 0 %, the middle of AMD's relative scale, when the range has it.
#[cfg_attr(not(windows), allow(dead_code))]
fn power_range(current: i32, range: IntRange, default: Option<i32>) -> Range {
    let default = default.or_else(|| {
        (range.min_value..=range.max_value)
            .contains(&0)
            .then_some(0)
    });
    Range {
        current: f64::from(current),
        default: default.map(f64::from),
        min: f64::from(range.min_value),
        max: f64::from(range.max_value),
        step: f64::from(range.step.max(1)),
        unreported: false,
    }
}

/// A plain value as ADLX states it (a voltage, a clock, a fan speed): its
/// range, the current value and the default where the driver has one.
#[cfg_attr(not(windows), allow(dead_code))]
fn int_control(
    unit: Unit,
    range: Result<IntRange, AdlxResult>,
    current: Result<i32, AdlxResult>,
    default: Option<i32>,
) -> Control {
    let (range, current) = match (range, current) {
        (Ok(r), Ok(c)) => (r, c),
        (Err(e), _) | (_, Err(e)) => return Control::unsupported(unit, read_text(e)),
    };
    if range.max_value < range.min_value {
        return Control::unsupported(unit, "The AMD driver states an empty range");
    }
    Control::Supported {
        unit,
        range: Range {
            current: f64::from(current),
            // A default outside the range is no default the card can take.
            default: default
                .filter(|d| (range.min_value..=range.max_value).contains(d))
                .map(f64::from),
            min: f64::from(range.min_value),
            max: f64::from(range.max_value),
            step: f64::from(range.step.max(1)),
            unreported: false,
        },
    }
}

/// An on/off setting (zero RPM) as 1 or 0.
#[cfg_attr(not(windows), allow(dead_code))]
fn toggle_control(current: Result<bool, AdlxResult>, default: Option<bool>) -> Control {
    match current {
        Ok(on) => Control::Supported {
            unit: Unit::Toggle,
            range: Range {
                current: f64::from(u8::from(on)),
                default: default.map(|d| f64::from(u8::from(d))),
                min: 0.0,
                max: 1.0,
                step: 1.0,
                unreported: false,
            },
        },
        Err(e) => Control::unsupported(Unit::Toggle, read_text(e)),
    }
}

/// AMD states the core and memory clock as a maximum frequency in MHz (some cards
/// and the SDK call it an offset). Candela shows it as an offset from the driver
/// default, like NVIDIA's: offset 0 is the default, and writing offset `x` sets
/// the maximum to `base + x`. Returns the range and that base.
///
/// Without the default (drivers before `...Tuning2_1`), a range that reaches
/// below 0 is an offset already (base 0); otherwise the offset is unknown.
#[cfg_attr(not(windows), allow(dead_code))]
fn as_offset(current: i32, range: IntRange, default: Option<i32>) -> Result<(Range, i32), String> {
    let base = match default {
        Some(d) => d,
        None if range.min_value < 0 => 0,
        None => {
            return Err(
                "This AMD driver doesn't state the default clock, so there is no offset to show: update AMD Software"
                    .into(),
            );
        }
    };
    let f = |v: i32| (i64::from(v) - i64::from(base)) as f64;
    Ok((
        Range {
            current: f(current),
            default: Some(0.0),
            min: f(range.min_value),
            max: f(range.max_value),
            step: f64::from(range.step.max(1)),
            unreported: false,
        },
        base,
    ))
}

/// The core voltage read first for each GPU since Candela started: the
/// ceiling where the driver states no default ([`voltage_ceiling`]). Kept
/// across the backend's reopening.
#[cfg_attr(not(windows), allow(dead_code))]
static FIRST_VOLTAGE: std::sync::Mutex<Vec<(String, i32)>> = std::sync::Mutex::new(Vec::new());

/// The highest core voltage Candela writes to GPU `id` (description 11: never
/// more voltage than stock, for every goal and by hand on the Performance
/// page): the driver's default (`IADLXManualGraphicsTuning2_1`), whether the
/// voltage is absolute (before RDNA 4) or an offset (RDNA 4). Without a default
/// (older drivers), the voltage read first since Candela started: never
/// above what the card had before Candela's first write in this run, and only
/// stricter after a restart (a voltage Candela lowered before is the next
/// run's ceiling; AMD's factory reset brings stock back). `current` is the
/// voltage read now; `None` while none was ever read.
#[cfg_attr(not(windows), allow(dead_code))]
fn voltage_ceiling(id: &str, default: Option<i32>, current: Option<i32>) -> Option<i32> {
    let mut first = FIRST_VOLTAGE.lock().unwrap_or_else(|e| e.into_inner());
    let seen = match first.iter().find(|(k, _)| k == id) {
        Some((_, v)) => Some(*v),
        None => {
            if let Some(v) = current {
                first.push((id.to_string(), v));
            }
            current
        }
    };
    default.or(seen)
}

/// The voltage control with its maximum lowered to `ceiling`.
#[cfg_attr(not(windows), allow(dead_code))]
fn cap_voltage(c: Control, ceiling: i32) -> Control {
    match c {
        Control::Supported { unit, range } if f64::from(ceiling) < range.min => Control::unsupported(
            unit,
            format!("The AMD driver's stock core voltage ({ceiling}) lies below its own range: Candela doesn't change it"),
        ),
        Control::Supported { unit, mut range } => {
            range.max = range.max.min(f64::from(ceiling));
            Control::Supported { unit, range }
        }
        other => other,
    }
}

/// Refuses a core voltage above `ceiling` ([`voltage_ceiling`]), or any while
/// the card's voltage wasn't read.
#[cfg_attr(not(windows), allow(dead_code))]
fn check_voltage(value: i32, ceiling: Option<i32>) -> Result<(), WriteError> {
    match ceiling {
        None => Err(WriteError::Failed(
            "Candela hasn't read this card's core voltage, so it doesn't change it".into(),
        )),
        Some(c) if value > c => Err(WriteError::Failed(format!(
            "Candela never sets the core voltage above stock ({c}), on any goal or by hand"
        ))),
        Some(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Finding F8: the voltage never goes above the driver's default, or
    /// without one above the voltage read first.
    #[test]
    fn the_voltage_stays_at_or_below_stock() {
        // RX 7900 XTX: 700-1200 mV, 1150 by default: the range ends at 1150.
        let c = int_control(Unit::Millivolt, Ok(range(700, 1200, 5)), Ok(1100), Some(1150));
        let ceiling = voltage_ceiling("adlx:test-default", Some(1150), Some(1100));
        assert_eq!(ceiling, Some(1150));
        let r = cap_voltage(c, 1150).range().unwrap().clone();
        assert_eq!((r.min, r.max, r.current, r.default), (700.0, 1150.0, 1100.0, Some(1150.0)));
        assert!(check_voltage(1150, ceiling).is_ok() && check_voltage(1000, ceiling).is_ok());
        assert!(matches!(check_voltage(1155, ceiling), Err(WriteError::Failed(m)) if m.contains("above stock")));
        // RDNA 4: an offset, 0 by default.
        assert_eq!(voltage_ceiling("adlx:test-rdna4", Some(0), Some(-30)), Some(0));
        assert!(check_voltage(10, Some(0)).is_err());
        // No default: the voltage read first, which a later reading (after
        // Candela lowered it, or another program raised it) doesn't move.
        assert_eq!(voltage_ceiling("adlx:test-first", None, Some(1100)), Some(1100));
        assert_eq!(voltage_ceiling("adlx:test-first", None, Some(1050)), Some(1100));
        assert_eq!(voltage_ceiling("adlx:test-first", None, Some(1180)), Some(1100));
        assert!(check_voltage(1120, Some(1100)).is_err());
        // Nothing read: nothing written.
        assert_eq!(voltage_ceiling("adlx:test-none", None, None), None);
        assert!(check_voltage(900, None).is_err());
        // A ceiling below the range: the voltage isn't changed at all.
        let c = int_control(Unit::Millivolt, Ok(range(700, 1200, 5)), Ok(1100), None);
        assert!(matches!(cap_voltage(c, 650), Control::Unsupported { .. }));
        let off = Control::unsupported(Unit::Millivolt, "no");
        assert_eq!(cap_voltage(off.clone(), 1000), off);
    }

    #[test]
    fn adlx_gpus_find_their_adl_adapter() {
        let a = r"PCI\VEN_1002&DEV_744C&SUBSYS_05061043&REV_C8\6&1A2B3C4D&0&00000019";
        let b = r"PCI\VEN_1002&DEV_7550&SUBSYS_24121EAE&REV_C0\6&99&0&00000008";
        let adl = vec![(0, a.to_string()), (4, b.to_lowercase())];
        assert_eq!(adl_adapter(a, &adl), Some(0));
        assert_eq!(adl_adapter(b, &adl), Some(4), "case doesn't matter");
        // ADL states another instance path: the hardware ids still match.
        assert_eq!(adl_adapter(r"PCI\VEN_1002&DEV_744C&SUBSYS_05061043&REV_C8\4&X&0", &adl), Some(0));
        assert_eq!(adl_adapter(r"PCI\VEN_1002&DEV_73BF&SUBSYS_0E3A1002&REV_C1\1", &adl), None);
        assert_eq!(adl_adapter("", &adl), None);
        // Two identical cards: only the exact PnP id tells them apart.
        let twins = vec![(0, a.to_string()), (8, a.replace("00000019", "00000029"))];
        assert_eq!(adl_adapter(&a.replace("00000019", "00000029"), &twins), Some(8));
        assert_eq!(adl_adapter(&a.replace("00000019", "00000039"), &twins), None);
    }

    fn range(min: i32, max: i32, step: i32) -> IntRange {
        IntRange {
            min_value: min,
            max_value: max,
            step,
        }
    }

    #[test]
    fn absolute_clocks_become_offsets_from_the_default() {
        // RDNA3: the maximum core clock is absolute, 500-3500 MHz, 2900 by default.
        let (r, base) = as_offset(3000, range(500, 3500, 1), Some(2900)).unwrap();
        assert_eq!(base, 2900);
        assert_eq!(
            (r.current, r.min, r.max, r.default),
            (100.0, -2400.0, 600.0, Some(0.0))
        );
        // RDNA4 style: already an offset, with or without the stated default.
        let (r, base) = as_offset(-50, range(-500, 500, 5), None).unwrap();
        assert_eq!((base, r.current, r.step), (0, -50.0, 5.0));
        assert_eq!(as_offset(-50, range(-500, 500, 5), Some(0)).unwrap().0, r);
        // An absolute range without its default can't be shown as an offset.
        assert!(as_offset(2900, range(500, 3500, 1), None).is_err());
    }

    #[test]
    fn power_limit_default_is_stock() {
        let r = power_range(5, range(-10, 15, 1), None);
        assert_eq!(
            (r.current, r.default, r.min, r.max, r.step),
            (5.0, Some(0.0), -10.0, 15.0, 1.0)
        );
        assert_eq!(
            power_range(5, range(-10, 15, 1), Some(-2)).default,
            Some(-2.0)
        );
        assert_eq!(power_range(5, range(5, 15, 0), None).default, None);
        assert_eq!(power_range(5, range(5, 15, 0), None).step, 1.0);
    }

    #[test]
    fn plain_values_keep_the_drivers_range_and_default() {
        // RX 7900 XTX in AMD Software: core voltage up to 1150 mV in steps of 5.
        let c = int_control(Unit::Millivolt, Ok(range(700, 1150, 5)), Ok(1100), Some(1150));
        let r = c.range().unwrap();
        assert_eq!(
            (r.current, r.default, r.min, r.max, r.step),
            (1100.0, Some(1150.0), 700.0, 1150.0, 5.0)
        );
        // A default the range doesn't hold is dropped; a step of 0 means 1.
        let c = int_control(Unit::Rpm, Ok(range(500, 3000, 0)), Ok(900), Some(-1));
        assert_eq!(c.range().unwrap().default, None);
        assert_eq!(c.range().unwrap().step, 1.0);
        let c = int_control(Unit::Percent, Err(ffi::ADLX_NOT_SUPPORTED), Ok(0), None);
        assert!(matches!(c, Control::Unsupported { unit: Unit::Percent, .. }));
        assert!(int_control(Unit::Mhz, Ok(range(10, 5, 1)), Ok(7), None).range().is_none());

        let z = toggle_control(Ok(true), Some(true));
        let r = z.range().unwrap();
        assert_eq!((r.current, r.default, r.min, r.max), (1.0, Some(1.0), 0.0, 1.0));
        assert_eq!(toggle_control(Ok(false), None).range().unwrap().current, 0.0);
        assert!(toggle_control(Err(ffi::ADLX_NOT_SUPPORTED), None).range().is_none());
    }

    #[test]
    fn ids_stay_the_same_across_restarts() {
        let pnp = r"PCI\VEN_1002&DEV_7550&SUBSYS_24301002&REV_C0\6&2C0F1C4C&0&00000019";
        let id = gpu_id(Some(pnp), Some(7)).unwrap();
        assert_eq!(id, gpu_id(Some(&pnp.to_lowercase()), None).unwrap());
        assert_eq!(id.len(), "adlx:".len() + 16);
        // FNV-1a's published test vector: the id is a fixed function of the string.
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(gpu_id(Some("  "), Some(7)).as_deref(), Some("adlx:unique7"));
        assert_eq!(gpu_id(None, None), None);
    }

    #[test]
    fn results_read_as_reasons() {
        assert_eq!(result_name(ffi::ADLX_RESET_NEEDED), "ADLX_RESET_NEEDED");
        assert_eq!(result_name(99), "ADLX result 99");
        assert_eq!(
            read_text(ffi::ADLX_NOT_SUPPORTED),
            "This card or driver doesn't offer it"
        );
        assert!(matches!(
            write_error(ffi::ADLX_NOT_SUPPORTED),
            WriteError::Unsupported(_)
        ));
        assert!(
            matches!(write_error(ffi::ADLX_RESET_NEEDED), WriteError::Failed(m) if m.contains("factory reset"))
        );
        assert!(matches!(
            write_error(ffi::ADLX_INVALID_OBJECT),
            WriteError::NotFound(_)
        ));
    }
}
