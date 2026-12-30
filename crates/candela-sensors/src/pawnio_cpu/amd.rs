//! AMD Zen processors (families 17h, 19h and 1Ah): temperature registers in the
//! System Management Network (SMN), read with PawnIO's `AMDFamily17` module.
//!
//! - `THM_TCON_CUR_TMP` (SMN 0x0005_9800) holds Tctl in bits 31:21, in 1/8 °C.
//!   49 °C come off when the range select bit 19 is set, or when both TJ_SEL
//!   bits 17:16 are set.
//! - Zen 2 and later (and some Zen 1 parts) have one register per CCD at a
//!   model-specific offset from `THM_TCON_CUR_TMP`: bits 10:0 in 1/8 °C minus
//!   49 °C, valid while bit 11 is set.
//! - A few early models report Tctl with a fixed offset over the die temperature
//!   (Tdie); they are recognised by their brand string.
//!
//! These are facts as Linux's k10temp driver and LibreHardwareMonitor use them
//! (both read for the facts only; no code was taken). Sources and what is
//! unverified: `docs/research/amd-cpu-temperature.md`.

/// The module blob, shipped next to `candela.exe`.
pub(crate) const MODULE_FILE: &str = "AMDFamily17.bin";
/// Reads an SMN register: in `[address]`, out `[value]`.
pub(crate) const FN_READ_SMN: &str = "ioctl_read_smn";
/// `THM_TCON_CUR_TMP`: Tctl.
pub(crate) const THM_TCON_CUR_TMP: u32 = 0x0005_9800;

const CUR_TEMP_SHIFT: u32 = 21;
const RANGE_SEL: u32 = 1 << 19;
const TJ_SEL: u32 = 0b11 << 16;
const CCD_VALID: u32 = 1 << 11;
const CCD_TEMP: u32 = 0x7FF;
/// What a read of a register that isn't there returns (PCI's error response).
const ALL_ONES: u32 = u32::MAX;

/// Whether this is a family the facts above cover (and the module accepts).
pub(crate) fn is_zen(family: u32) -> bool {
    matches!(family, 0x17 | 0x19 | 0x1A)
}

/// Tctl in °C from `THM_TCON_CUR_TMP`.
pub(crate) fn decode_tctl(raw: u32) -> f64 {
    let celsius = f64::from(raw >> CUR_TEMP_SHIFT) * 0.125;
    if raw & RANGE_SEL != 0 || raw & TJ_SEL == TJ_SEL {
        celsius - 49.0
    } else {
        celsius
    }
}

/// A CCD's temperature in °C, or `None` while its register isn't valid.
pub(crate) fn decode_ccd(raw: u32) -> Option<f64> {
    if raw == ALL_ONES || raw & CCD_VALID == 0 {
        return None;
    }
    Some(f64::from(raw & CCD_TEMP) * 0.125 - 49.0)
}

/// Where a model's per-CCD temperature registers are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CcdRegisters {
    /// SMN address of CCD 0; the others follow every 4 bytes.
    pub first: u32,
    /// How many registers to look at; absent CCDs read as not valid.
    pub count: u32,
}

impl CcdRegisters {
    pub(crate) fn address(self, ccd: u32) -> u32 {
        self.first + 4 * ccd
    }
}

/// The CCD registers of a family and model, if known.
pub(crate) fn ccd_registers(family: u32, model: u32) -> Option<CcdRegisters> {
    let (offset, count) = match (family, model) {
        // Zen and Zen+ (Summit Ridge, Pinnacle Ridge, Raven Ridge, Picasso).
        (0x17, 0x01 | 0x08 | 0x11 | 0x18) => (0x154, 4),
        // Zen 2: Castle Peak, Cyan Skillfish, Renoir, Lucienne, Matisse.
        (0x17, 0x31 | 0x47 | 0x60 | 0x68 | 0x71) => (0x154, 8),
        // Mendocino.
        (0x17, 0xA0..=0xAF) => (0x300, 8),
        // Zen 3: Milan, Chagall, Vermeer, Cezanne.
        (0x19, 0x00..=0x01 | 0x08 | 0x21 | 0x50..=0x5F) => (0x154, 8),
        // Rembrandt.
        (0x19, 0x40..=0x4F) => (0x300, 8),
        // Zen 4 desktop and mobile: Raphael (Ryzen 7000), Phoenix (Ryzen 8000G).
        (0x19, 0x60..=0x7F) => (0x308, 8),
        // Zen 4 server and Threadripper 7000: Genoa, Storm Peak, Bergamo, Siena.
        (0x19, 0x10..=0x1F | 0xA0..=0xAF) => (0x300, 12),
        // Zen 5 server and Threadripper 9000: Turin, Shimada Peak.
        (0x1A, 0x00..=0x1F) => (0x1F0, 16),
        // Zen 5 desktop: Granite Ridge (Ryzen 9000).
        (0x1A, 0x40..=0x4F) => (0x308, 8),
        _ => return None,
    };
    Some(CcdRegisters {
        first: THM_TCON_CUR_TMP + offset,
        count,
    })
}

/// Models whose Tctl runs ahead of Tdie, by brand string, with the offset in °C.
const TCTL_OFFSETS: [(&str, f64); 6] = [
    ("AMD Ryzen 5 1600X", 20.0),
    ("AMD Ryzen 7 1700X", 20.0),
    ("AMD Ryzen 7 1800X", 20.0),
    ("AMD Ryzen 7 2700X", 10.0),
    // Threadripper 1900X, 1920X, 1950X.
    ("AMD Ryzen Threadripper 19", 27.0),
    // Threadripper 2920X, 2950X, 2970WX, 2990WX.
    ("AMD Ryzen Threadripper 29", 27.0),
];

/// How far Tctl is above Tdie on this processor, where that is known; all of
/// these are family 17h. Elsewhere Tctl is the die temperature.
pub(crate) fn tctl_offset(family: u32, brand: &str) -> Option<f64> {
    if family != 0x17 {
        return None;
    }
    TCTL_OFFSETS
        .iter()
        .find(|(name, _)| brand.contains(name))
        .map(|&(_, offset)| offset)
}

/// What to read on one AMD processor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Plan {
    pub ccds: Option<CcdRegisters>,
    /// Tctl minus this is Tdie (reported as its own reading).
    pub tctl_offset: Option<f64>,
}

impl Plan {
    pub(crate) fn new(family: u32, model: u32, brand: &str) -> Self {
        Self {
            ccds: ccd_registers(family, model),
            tctl_offset: tctl_offset(family, brand),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// `THM_TCON_CUR_TMP` for `celsius`, in the range that subtracts 49 °C when
    /// `range_sel` is set.
    pub(crate) fn tctl_raw(celsius: f64, range_sel: bool) -> u32 {
        let value = if range_sel { celsius + 49.0 } else { celsius };
        let eighths = (value * 8.0).round() as u32;
        (eighths << CUR_TEMP_SHIFT) | if range_sel { RANGE_SEL } else { 0 }
    }

    /// A valid CCD register for `celsius`.
    pub(crate) fn ccd_raw(celsius: f64) -> u32 {
        CCD_VALID | ((celsius + 49.0) * 8.0).round() as u32
    }

    #[test]
    fn tctl_with_and_without_the_49_degree_range() {
        // 0x2A8 eighths = 85 °C as read.
        assert_eq!(decode_tctl(0x2A8 << 21), 85.0);
        // Range select: the same raw value is 36 °C.
        assert_eq!(decode_tctl((0x2A8 << 21) | RANGE_SEL), 36.0);
        // Both TJ_SEL bits mean the same, even with range select clear.
        assert_eq!(decode_tctl((0x2A8 << 21) | TJ_SEL), 36.0);
        // One TJ_SEL bit alone does not.
        assert_eq!(decode_tctl((0x2A8 << 21) | (1 << 16)), 85.0);
        assert_eq!(decode_tctl((0x2A8 << 21) | (1 << 17)), 85.0);
        // The low bits (other fields) are ignored; 1/8 °C resolution.
        assert_eq!(decode_tctl((0x1F5 << 21) | 0x0001_0FFF), 62.625);
        assert_eq!(decode_tctl(tctl_raw(45.875, true)), 45.875);
        assert_eq!(decode_tctl(tctl_raw(71.5, false)), 71.5);
        assert_eq!(decode_tctl(0), 0.0);
        // What a failed read gives: far outside any real temperature.
        assert!(decode_tctl(ALL_ONES) > 200.0);
    }

    #[test]
    fn ccds_count_only_while_valid() {
        // 0x2E0 eighths = 92 °C, minus 49 °C.
        assert_eq!(decode_ccd(CCD_VALID | 0x2E0), Some(43.0));
        assert_eq!(decode_ccd(ccd_raw(58.25)), Some(58.25));
        // Not valid: absent or not reporting.
        assert_eq!(decode_ccd(0x2E0), None);
        assert_eq!(decode_ccd(0), None);
        // The error response has the valid bit set but means "no register".
        assert_eq!(decode_ccd(ALL_ONES), None);
        // Bits above the valid bit are ignored.
        assert_eq!(decode_ccd(0xFFFF_F000 | CCD_VALID | 0x2E0), Some(43.0));
    }

    #[test]
    fn ccd_registers_by_family_and_model() {
        let at = |family, model| ccd_registers(family, model).map(|c| (c.first, c.count));
        // Zen 4 and Zen 5 desktop (AM5: Ryzen 7000, 8000G, 9000).
        assert_eq!(at(0x19, 0x61), Some((0x0005_9B08, 8)));
        assert_eq!(at(0x19, 0x75), Some((0x0005_9B08, 8)));
        assert_eq!(at(0x1A, 0x44), Some((0x0005_9B08, 8)));
        // Zen 2 and Zen 3 desktop.
        assert_eq!(at(0x17, 0x71), Some((0x0005_9954, 8)));
        assert_eq!(at(0x19, 0x21), Some((0x0005_9954, 8)));
        // Zen and Zen+.
        assert_eq!(at(0x17, 0x01), Some((0x0005_9954, 4)));
        assert_eq!(at(0x17, 0x08), Some((0x0005_9954, 4)));
        // Mendocino, Rembrandt.
        assert_eq!(at(0x17, 0xA0), Some((0x0005_9B00, 8)));
        assert_eq!(at(0x19, 0x44), Some((0x0005_9B00, 8)));
        // Servers and Threadripper.
        assert_eq!(at(0x19, 0x11), Some((0x0005_9B00, 12)));
        assert_eq!(at(0x19, 0xA0), Some((0x0005_9B00, 12)));
        assert_eq!(at(0x1A, 0x02), Some((0x0005_99F0, 16)));
        // Models without known CCD registers (Tctl is still read).
        assert_eq!(at(0x17, 0x90), None);
        assert_eq!(at(0x19, 0x30), None);
        assert_eq!(at(0x1A, 0x20), None);
        assert_eq!(at(0x1A, 0x60), None);
        // Not Zen at all.
        assert_eq!(at(0x15, 0x02), None);
        let c = ccd_registers(0x1A, 0x44).unwrap();
        assert_eq!(c.address(0), 0x0005_9B08);
        assert_eq!(c.address(1), 0x0005_9B0C);
        assert_eq!(c.address(7), 0x0005_9B24);
    }

    #[test]
    fn tdie_offsets_only_for_the_listed_models() {
        assert_eq!(
            tctl_offset(0x17, "AMD Ryzen 7 1700X Eight-Core Processor"),
            Some(20.0)
        );
        assert_eq!(
            tctl_offset(0x17, "AMD Ryzen 5 1600X Six-Core Processor"),
            Some(20.0)
        );
        assert_eq!(
            tctl_offset(0x17, "AMD Ryzen 7 2700X Eight-Core Processor"),
            Some(10.0)
        );
        assert_eq!(
            tctl_offset(0x17, "AMD Ryzen Threadripper 1950X 16-Core Processor"),
            Some(27.0)
        );
        assert_eq!(
            tctl_offset(0x17, "AMD Ryzen Threadripper 2990WX 32-Core Processor"),
            Some(27.0)
        );
        // The same names without X, later models and other families: none.
        assert_eq!(
            tctl_offset(0x17, "AMD Ryzen 7 1700 Eight-Core Processor"),
            None
        );
        assert_eq!(
            tctl_offset(0x17, "AMD Ryzen 7 2700 Eight-Core Processor"),
            None
        );
        assert_eq!(
            tctl_offset(0x17, "AMD Ryzen 5 2600X Six-Core Processor"),
            None
        );
        assert_eq!(
            tctl_offset(0x17, "AMD Ryzen Threadripper 3970X 32-Core Processor"),
            None
        );
        assert_eq!(tctl_offset(0x19, "AMD Ryzen 7 1700X"), None);
        assert_eq!(
            tctl_offset(0x1A, "AMD Ryzen 9 9950X3D 16-Core Processor"),
            None
        );
        let plan = Plan::new(0x1A, 0x44, "AMD Ryzen 9 9950X3D 16-Core Processor");
        assert_eq!(plan.tctl_offset, None);
        assert_eq!(plan.ccds.map(|c| c.first), Some(0x0005_9B08));
        assert!(is_zen(0x17) && is_zen(0x19) && is_zen(0x1A));
        assert!(!is_zen(0x15) && !is_zen(0x18) && !is_zen(0x1B));
    }
}
