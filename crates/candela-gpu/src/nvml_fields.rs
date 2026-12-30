//! What NVML gives through `nvmlDeviceGetFieldValues` beyond the plain calls:
//! the PCI Express error counters and the power of each of NVML's power scopes
//! (the GPU alone, the whole module, the memory). Every field id and scope is in
//! NVIDIA's `nvml.h` (NVML 12.x); see docs/protocols/nvml-blackwell-readings.md.
//! Reads only, shared by the GPU page (`nvml_live`) and the Sensors page
//! (`candela_sensors`' NVML source).
//!
//! A field the card or driver doesn't have answers its own error inside the one
//! call (GeForce cards have no module or memory power, older drivers no PCIe
//! counters); such a field is left out, never shown as 0.
//!
//! `nvml-wrapper`'s `field_values_for` always asks for scope 0, so the call is
//! made through the loaded library with each field's scope set.

use nvml_wrapper::error::{NvmlError, nvml_sym, nvml_try};
use nvml_wrapper::sys_exports::field_id as fi;
use nvml_wrapper::{Device, Nvml};
use serde::Serialize;

/// One PCI Express counter of `nvml.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcieField {
    /// The key in `GET /api/gpu` and in sensor ids (`pcie_replay`).
    pub id: &'static str,
    /// What the Sensors page calls it.
    pub label: &'static str,
    pub field: u32,
}

const fn pcie(id: &'static str, label: &'static str, field: u32) -> PcieField {
    PcieField { id, label, field }
}

/// The counters, in the order the GPU page lists them. Each counts since the
/// driver loaded (`nvml.h`: "PCIe replay counter", "PCIe ... count").
pub const PCIE_FIELDS: [PcieField; 14] = [
    pcie("replay", "PCIe replays", fi::NVML_FI_DEV_PCIE_REPLAY_COUNTER),
    pcie("replay_rollover", "PCIe replay rollovers", fi::NVML_FI_DEV_PCIE_REPLAY_ROLLOVER_COUNTER),
    pcie("recovery", "PCIe link recoveries", fi::NVML_FI_DEV_PCIE_L0_TO_RECOVERY_COUNTER),
    pcie("correctable", "PCIe correctable errors", fi::NVML_FI_DEV_PCIE_COUNT_CORRECTABLE_ERRORS),
    pcie("non_fatal", "PCIe non-fatal errors", fi::NVML_FI_DEV_PCIE_COUNT_NON_FATAL_ERROR),
    pcie("fatal", "PCIe fatal errors", fi::NVML_FI_DEV_PCIE_COUNT_FATAL_ERROR),
    pcie("receiver", "PCIe receiver errors", fi::NVML_FI_DEV_PCIE_COUNT_RECEIVER_ERROR),
    pcie("lcrc", "PCIe LCRC errors", fi::NVML_FI_DEV_PCIE_COUNT_LCRC_ERROR),
    pcie("lane", "PCIe lane errors", fi::NVML_FI_DEV_PCIE_COUNT_LANE_ERROR),
    pcie("unsupported_req", "PCIe unsupported requests", fi::NVML_FI_DEV_PCIE_COUNT_UNSUPPORTED_REQ),
    pcie("bad_tlp", "PCIe bad TLPs", fi::NVML_FI_DEV_PCIE_COUNT_BAD_TLP),
    pcie("bad_dllp", "PCIe bad DLLPs", fi::NVML_FI_DEV_PCIE_COUNT_BAD_DLLP),
    pcie("nak_received", "PCIe NAKs received", fi::NVML_FI_DEV_PCIE_COUNT_NAKS_RECEIVED),
    pcie("nak_sent", "PCIe NAKs sent", fi::NVML_FI_DEV_PCIE_COUNT_NAKS_SENT),
];

/// `nvml.h`'s power scopes.
const SCOPE_MODULE: u32 = nvml_wrapper_sys::bindings::NVML_POWER_SCOPE_MODULE;
const SCOPE_MEMORY: u32 = nvml_wrapper_sys::bindings::NVML_POWER_SCOPE_MEMORY;

/// One counter as read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct PcieCount {
    pub id: &'static str,
    pub count: u64,
}

/// What one call read; `None` and missing counters where the card has none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fields {
    /// The counters the driver gave, in [`PCIE_FIELDS`]' order.
    pub pcie: Vec<PcieCount>,
    /// The whole module (GPU and memory), W.
    pub power_module_w: Option<f64>,
    /// The memory alone, W.
    pub power_memory_w: Option<f64>,
}

/// A field's value as a number, from `nvml.h`'s value types; `None` for a type
/// it doesn't name.
fn value_of(kind: u32, raw: &nvml_wrapper_sys::bindings::nvmlValue_t) -> Option<f64> {
    // SAFETY: the union member read is the one `valueType` names (nvml.h).
    unsafe {
        Some(match kind {
            0 => raw.dVal,
            1 => f64::from(raw.uiVal),
            2 => raw.ulVal as f64,
            3 => raw.ullVal as f64,
            4 => raw.sllVal as f64,
            5 => f64::from(raw.siVal),
            6 => f64::from(raw.usVal),
            _ => return None,
        })
    }
}

/// The asked (field, scope) pairs as one call's answers: `Some(value)` where the
/// field read, `None` where the driver answered an error for it.
fn read_raw(nvml: &Nvml, dev: &Device<'_>, ask: &[(u32, u32)]) -> Result<Vec<Option<f64>>, NvmlError> {
    use nvml_wrapper_sys::bindings::nvmlFieldValue_t;
    let sym = nvml_sym(nvml.lib().nvmlDeviceGetFieldValues.as_ref())?;
    let mut values: Vec<nvmlFieldValue_t> = ask
        .iter()
        .map(|&(field, scope)| {
            // SAFETY: a plain C struct of numbers and a union of numbers, for
            // which all zero bits are a valid value.
            let mut v: nvmlFieldValue_t = unsafe { std::mem::zeroed() };
            v.fieldId = field;
            v.scopeId = scope;
            v
        })
        .collect();
    let count = i32::try_from(values.len()).unwrap_or(i32::MAX);
    // SAFETY: the handle belongs to this NVML instance, which outlives the call;
    // NVML fills `count` entries of the array it is given.
    unsafe { nvml_try(sym(dev.handle(), count, values.as_mut_ptr()))? };
    Ok(values.iter().map(|v| (v.nvmlReturn == 0).then(|| value_of(v.valueType, &v.value)).flatten()).collect())
}

/// The answers of one call as [`Fields`]: a counter must be a whole number of 0
/// or more, a power a positive number of watts (milliwatts in `nvml.h`).
pub fn fields_from(answers: &[Option<f64>]) -> Fields {
    let mut out = Fields::default();
    for (f, v) in PCIE_FIELDS.iter().zip(answers) {
        if let Some(v) = v.filter(|v| v.is_finite() && *v >= 0.0) {
            out.pcie.push(PcieCount { id: f.id, count: v as u64 });
        }
    }
    let watts = |i: usize| answers.get(i).copied().flatten().filter(|mw| mw.is_finite() && *mw > 0.0 && *mw < 5_000_000.0).map(|mw| mw / 1000.0);
    let n = PCIE_FIELDS.len();
    // The average where the card has it (Ampere and newer), else the instant.
    out.power_module_w = watts(n).or(watts(n + 1));
    out.power_memory_w = watts(n + 2).or(watts(n + 3));
    out
}

/// What to ask for, in the order [`fields_from`] reads the answers.
pub fn asked() -> Vec<(u32, u32)> {
    let mut ask: Vec<(u32, u32)> = PCIE_FIELDS.iter().map(|f| (f.field, 0)).collect();
    for scope in [SCOPE_MODULE, SCOPE_MEMORY] {
        ask.push((fi::NVML_FI_DEV_POWER_AVERAGE, scope));
        ask.push((fi::NVML_FI_DEV_POWER_INSTANT, scope));
    }
    ask
}

/// Reads the counters and scoped powers of one card in one call. A driver
/// without the call, or one that refuses it, gives empty [`Fields`].
pub fn read(nvml: &Nvml, dev: &Device<'_>) -> Result<Fields, NvmlError> {
    Ok(fields_from(&read_raw(nvml, dev, &asked())?))
}

/// [`read`] without the counters (their list is empty): the driver answers the
/// powers at once, while the counters take it milliseconds.
pub fn read_powers(nvml: &Nvml, dev: &Device<'_>) -> Result<Fields, NvmlError> {
    let mut answers = vec![None; PCIE_FIELDS.len()];
    answers.extend(read_raw(nvml, dev, &asked()[PCIE_FIELDS.len()..])?);
    Ok(fields_from(&answers))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_become_counters_and_powers() {
        let n = PCIE_FIELDS.len();
        let mut a = vec![None; n + 4];
        a[0] = Some(0.0); // replays
        a[2] = Some(9.0); // link recoveries
        a[3] = Some(-1.0); // nonsense: left out
        a[n] = None; // module average: not on this card
        a[n + 1] = Some(612_000.0); // module instant, mW
        a[n + 2] = Some(48_500.0); // memory average
        a[n + 3] = Some(51_000.0);
        let f = fields_from(&a);
        assert_eq!(f.pcie, vec![PcieCount { id: "replay", count: 0 }, PcieCount { id: "recovery", count: 9 }]);
        assert_eq!(f.power_module_w, Some(612.0));
        assert_eq!(f.power_memory_w, Some(48.5));
        // A GeForce card: no scope but the GPU's, no counters on an old driver.
        assert_eq!(fields_from(&vec![None; n + 4]), Fields::default());
        assert_eq!(fields_from(&[]), Fields::default());
    }

    #[test]
    fn asks_each_documented_field_once() {
        let ask = asked();
        assert_eq!(ask.len(), PCIE_FIELDS.len() + 4);
        assert_eq!(ask[0], (94, 0), "NVML_FI_DEV_PCIE_REPLAY_COUNTER");
        assert_eq!(ask[PCIE_FIELDS.len()], (185, 1), "average power, module scope");
        assert_eq!(ask[PCIE_FIELDS.len() + 3], (186, 2), "instant power, memory scope");
        let mut ids: Vec<&str> = PCIE_FIELDS.iter().map(|f| f.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), PCIE_FIELDS.len());
    }
}
