//! Which processor this is, from CPUID: vendor, family, model, brand string and
//! whether the Intel package temperature MSRs exist.
//!
//! Family and model follow the rule both vendors document for CPUID leaf 1: the
//! extended family is added when the base family is Fh, and the extended model
//! goes in front of the base model when the base family is Fh (AMD and Intel)
//! or 6 (Intel).

/// The registers one CPUID leaf returns: EAX, EBX, ECX, EDX.
pub(crate) type Regs = [u32; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Vendor {
    Amd,
    Intel,
    Other,
}

/// What CPUID says about the processor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CpuId {
    pub vendor: Vendor,
    /// The vendor string, e.g. `"AuthenticAMD"`.
    pub vendor_name: String,
    pub family: u32,
    pub model: u32,
    pub stepping: u32,
    /// The brand string, e.g. `"AMD Ryzen 9 9950X3D 16-Core Processor"`, trimmed;
    /// empty if the processor has none.
    pub brand: String,
    /// CPUID leaf 6 EAX bit 6 (PTM): the package thermal status MSRs exist.
    pub package_thermal: bool,
}

const VENDOR_LEAF: u32 = 0;
const VERSION_LEAF: u32 = 1;
const THERMAL_LEAF: u32 = 6;
const PTM: u32 = 1 << 6;
const EXTENDED_LEAF: u32 = 0x8000_0000;
const BRAND_LEAVES: [u32; 3] = [0x8000_0002, 0x8000_0003, 0x8000_0004];

impl CpuId {
    /// Identifies a processor from its CPUID leaves (`cpuid(leaf)` with subleaf 0).
    pub(crate) fn decode(cpuid: impl Fn(u32) -> Regs) -> Self {
        let [max_leaf, ebx, ecx, edx] = cpuid(VENDOR_LEAF);
        let vendor_name = text(&[ebx, edx, ecx]);
        let vendor = match vendor_name.as_str() {
            "AuthenticAMD" => Vendor::Amd,
            "GenuineIntel" => Vendor::Intel,
            _ => Vendor::Other,
        };
        let version = if max_leaf >= VERSION_LEAF {
            cpuid(VERSION_LEAF)[0]
        } else {
            0
        };
        let (family, model, stepping) = family_model(vendor, version);
        let package_thermal = max_leaf >= THERMAL_LEAF && cpuid(THERMAL_LEAF)[0] & PTM != 0;
        // Leaf 8000_0000h gives the highest extended leaf; without extended
        // leaves some processors repeat a basic leaf instead.
        let max_extended = cpuid(EXTENDED_LEAF)[0];
        let brand =
            if max_extended & 0xFFFF_0000 == EXTENDED_LEAF && max_extended >= BRAND_LEAVES[2] {
                let regs: Vec<u32> = BRAND_LEAVES.iter().flat_map(|&leaf| cpuid(leaf)).collect();
                text(&regs)
            } else {
                String::new()
            };
        Self {
            vendor,
            vendor_name,
            family,
            model,
            stepping,
            brand,
            package_thermal,
        }
    }
}

/// The bytes of `regs`, little-endian, up to the first NUL, trimmed.
fn text(regs: &[u32]) -> String {
    let bytes: Vec<u8> = regs.iter().flat_map(|r| r.to_le_bytes()).collect();
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

/// Family, model and stepping from CPUID leaf 1 EAX.
pub(crate) fn family_model(vendor: Vendor, eax: u32) -> (u32, u32, u32) {
    let stepping = eax & 0xF;
    let base_model = (eax >> 4) & 0xF;
    let base_family = (eax >> 8) & 0xF;
    let ext_model = (eax >> 16) & 0xF;
    let ext_family = (eax >> 20) & 0xFF;
    let family = if base_family == 0xF {
        base_family + ext_family
    } else {
        base_family
    };
    let extended = base_family == 0xF || (vendor == Vendor::Intel && base_family == 0x6);
    let model = if extended {
        (ext_model << 4) | base_model
    } else {
        base_model
    };
    (family, model, stepping)
}

/// This machine's processor; `None` without CPUID (not x86-64).
#[cfg(target_arch = "x86_64")]
pub(crate) fn this_cpu() -> Option<CpuId> {
    Some(CpuId::decode(|leaf| {
        // SAFETY: every x86-64 processor has CPUID, which only reads. (Newer
        // toolchains declare the intrinsic safe, hence the allow.)
        #[allow(unused_unsafe)]
        let r = unsafe { std::arch::x86_64::__cpuid_count(leaf, 0) };
        [r.eax, r.ebx, r.ecx, r.edx]
    }))
}

/// This machine's processor; `None` without CPUID (not x86-64).
#[cfg(not(target_arch = "x86_64"))]
pub(crate) fn this_cpu() -> Option<CpuId> {
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// CPUID leaves of a made-up processor: the vendor string, leaf 1 EAX,
    /// leaf 6 EAX and the brand string.
    pub(crate) fn leaves(
        vendor: &str,
        version: u32,
        thermal: u32,
        brand: &str,
    ) -> impl Fn(u32) -> Regs {
        let vendor = words(vendor, 3);
        let brand = words(brand, 12);
        move |leaf| match leaf {
            0 => [6, vendor[0], vendor[2], vendor[1]],
            1 => [version, 0, 0, 0],
            6 => [thermal, 0, 0, 0],
            0x8000_0000 => [0x8000_0008, 0, 0, 0],
            0x8000_0002..=0x8000_0004 => {
                let i = (leaf - 0x8000_0002) as usize * 4;
                [brand[i], brand[i + 1], brand[i + 2], brand[i + 3]]
            }
            _ => [0; 4],
        }
    }

    /// `text` as `n` little-endian words, NUL-padded.
    fn words(text: &str, n: usize) -> Vec<u32> {
        let mut bytes = text.as_bytes().to_vec();
        bytes.resize(n * 4, 0);
        bytes
            .chunks(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }

    #[test]
    fn family_and_model_of_known_processors() {
        // Ryzen 9 7950X3D (Raphael), as read on the development machine.
        assert_eq!(family_model(Vendor::Amd, 0x00A6_0F12), (0x19, 0x61, 2));
        // Ryzen 9000 (Granite Ridge).
        assert_eq!(family_model(Vendor::Amd, 0x00B4_0F40), (0x1A, 0x44, 0));
        // Ryzen 7 1800X (Summit Ridge).
        assert_eq!(family_model(Vendor::Amd, 0x0080_0F11), (0x17, 0x01, 1));
        // Ryzen 5000 (Vermeer).
        assert_eq!(family_model(Vendor::Amd, 0x00A2_0F10), (0x19, 0x21, 0));
        // FX-8350 (Piledriver).
        assert_eq!(family_model(Vendor::Amd, 0x0060_0F20), (0x15, 0x02, 0));
        // Core i9-13900K (Raptor Lake): family 6 uses the extended model too.
        assert_eq!(family_model(Vendor::Intel, 0x000B_0671), (0x06, 0xB7, 1));
        // On AMD the extended model only counts with base family Fh.
        assert_eq!(family_model(Vendor::Amd, 0x0001_0661), (0x06, 0x06, 1));
    }

    #[test]
    fn decodes_vendor_brand_and_thermal_features() {
        let amd = CpuId::decode(leaves(
            "AuthenticAMD",
            0x00B4_0F40,
            0,
            "AMD Ryzen 9 9950X3D 16-Core Processor           ",
        ));
        assert_eq!(amd.vendor, Vendor::Amd);
        assert_eq!(amd.vendor_name, "AuthenticAMD");
        assert_eq!((amd.family, amd.model, amd.stepping), (0x1A, 0x44, 0));
        assert_eq!(amd.brand, "AMD Ryzen 9 9950X3D 16-Core Processor");
        assert!(!amd.package_thermal);

        let intel = CpuId::decode(leaves(
            "GenuineIntel",
            0x000B_0671,
            0x0000_0077,
            "       13th Gen Intel(R) Core(TM) i9-13900K",
        ));
        assert_eq!(intel.vendor, Vendor::Intel);
        assert_eq!((intel.family, intel.model), (6, 0xB7));
        assert_eq!(intel.brand, "13th Gen Intel(R) Core(TM) i9-13900K");
        assert!(intel.package_thermal);

        let other = CpuId::decode(leaves("HygonGenuine", 0x0090_0F01, 0, "Hygon C86 3185"));
        assert_eq!(other.vendor, Vendor::Other);
        assert_eq!(other.family, 0x18);
    }

    #[test]
    fn copes_with_missing_leaves() {
        // Only leaf 0 and no extended leaves (leaf 8000_0000h echoes leaf 0).
        let cpu = CpuId::decode(|leaf| match leaf {
            0 => [
                0,
                u32::from_le_bytes(*b"Genu"),
                u32::from_le_bytes(*b"ntel"),
                u32::from_le_bytes(*b"ineI"),
            ],
            _ => [0x0000_000D, 0, 0, 0],
        });
        assert_eq!(cpu.vendor, Vendor::Intel);
        assert_eq!((cpu.family, cpu.model), (0, 0));
        assert!(cpu.brand.is_empty());
        assert!(!cpu.package_thermal);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn identifies_this_machine() {
        let cpu = this_cpu().expect("x86-64 has CPUID");
        assert!(cpu.family >= 6, "{cpu:?}");
        assert!(!cpu.vendor_name.is_empty());
    }
}
