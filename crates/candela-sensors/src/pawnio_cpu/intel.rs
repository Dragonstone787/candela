//! Intel processors: the package temperature from two MSRs, read with PawnIO's
//! `IntelMSR` module (which only allows reading a fixed list of MSRs; both of
//! these are on it).
//!
//! - `MSR_TEMPERATURE_TARGET` (1A2h) bits 23:16: TjMax in °C, the temperature the
//!   digital readouts count down from.
//! - `IA32_PACKAGE_THERM_STATUS` (1B1h) bits 22:16: how many °C the package is
//!   below TjMax. It exists when CPUID leaf 6 EAX bit 6 (PTM) is set.
//!
//! Both are package-wide, so it doesn't matter which core the read runs on.
//! Facts from Intel's SDM volume 4, as Linux's coretemp driver and
//! LibreHardwareMonitor use them (read for the facts only).

/// The module blob, shipped next to `candela.exe`.
pub(crate) const MODULE_FILE: &str = "IntelMSR.bin";
/// Reads an MSR: in `[msr]`, out `[value]`.
pub(crate) const FN_READ_MSR: &str = "ioctl_read_msr";
pub(crate) const IA32_PACKAGE_THERM_STATUS: u32 = 0x1B1;
pub(crate) const MSR_TEMPERATURE_TARGET: u32 = 0x1A2;

/// TjMax in °C from `MSR_TEMPERATURE_TARGET`; `None` when the field is 0
/// (not reported).
pub(crate) fn decode_tjmax(raw: u64) -> Option<f64> {
    let tjmax = (raw >> 16) & 0xFF;
    (tjmax != 0).then_some(tjmax as f64)
}

/// The package temperature in °C from `IA32_PACKAGE_THERM_STATUS`.
pub(crate) fn decode_package(raw: u64, tjmax: f64) -> f64 {
    tjmax - ((raw >> 16) & 0x7F) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_temperature_counts_down_from_tjmax() {
        // TjMax 100 °C, with the TCC offset and other fields set around it.
        let target = 0x0A64_0A00u64;
        assert_eq!(decode_tjmax(target), Some(100.0));
        assert_eq!(decode_tjmax(0x0069_0000), Some(105.0));
        assert_eq!(decode_tjmax(0x0A00_FFFF), None);
        // 38 °C below TjMax, with status and log bits set.
        let status = 0x8826_0AAA_u64;
        assert_eq!(decode_package(status, 100.0), 62.0);
        // Bit 23 is not part of the readout.
        assert_eq!(decode_package(0x00A6_0000, 100.0), 62.0);
        assert_eq!(decode_package(0, 105.0), 105.0);
    }
}
