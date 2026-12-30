//! Picking the Vulkan device that is the card Candela reads (description 3.3),
//! and refusing rather than guessing: a result put down to the wrong card is
//! worse than no result.
//!
//! In order:
//!
//! 1. the device UUID, where Candela knows the card's (NVIDIA: NVML's UUID is the
//!    Vulkan device UUID, observed in 13.1; for AMD and Intel nobody confirms
//!    what the UUID holds, so it is never used there);
//! 2. the PCI address (domain, bus, device, function, as numbers) with the vendor
//!    id, where both sides have it;
//! 3. the LUID on Windows, where both sides have it and Vulkan says it is valid;
//! 4. one exception (description 3.3, B): exactly one device of the card's vendor,
//!    whose bus Vulkan doesn't report. When Vulkan reports a bus and it differs,
//!    no.
//!
//! A CPU device (lavapipe) is never taken for a card; only the explicit CPU mode
//! (tests) picks it, and then only it.

use crate::logs::PciAddr;
use serde::{Deserialize, Serialize};

/// Vulkan's device types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceType {
    Other,
    Integrated,
    Discrete,
    Virtual,
    Cpu,
}

impl DeviceType {
    pub fn from_vk(v: u32) -> Self {
        match v {
            1 => DeviceType::Integrated,
            2 => DeviceType::Discrete,
            3 => DeviceType::Virtual,
            4 => DeviceType::Cpu,
            _ => DeviceType::Other,
        }
    }
}

/// What Vulkan says about one physical device (description 4.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VkDevice {
    /// Its place in Vulkan's list (only within one enumeration).
    pub index: usize,
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub kind: DeviceType,
    /// `major.minor.patch`.
    pub api_version: String,
    /// The device UUID, as 32 hex digits.
    pub uuid: String,
    /// The LUID, as 16 hex digits, when Vulkan says it is valid.
    pub luid: Option<String>,
    pub pci: Option<PciAddr>,
    pub driver_id: Option<u32>,
    pub driver_name: Option<String>,
    pub driver_info: Option<String>,
    /// The device fault and memory budget extensions are there.
    pub fault_ext: bool,
    pub budget_ext: bool,
}

/// What Candela knows about the card to test.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardIdentity {
    /// PCI vendor id (0 when unknown).
    pub vendor: u32,
    pub device_id: Option<u32>,
    /// NVML's UUID (`GPU-a1b2c3d4-0102-…`), for NVIDIA cards.
    pub nvml_uuid: Option<String>,
    pub pci: Option<PciAddr>,
    /// The adapter LUID, 16 hex digits (Windows).
    pub luid: Option<String>,
}

/// How a device was matched.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Matched {
    Uuid,
    PciAddress,
    Luid,
    /// The only device of the vendor, its bus not reported.
    OnlyOfVendor,
    /// The CPU device, in CPU mode.
    CpuMode,
}

impl Matched {
    pub fn words(self) -> &'static str {
        match self {
            Matched::Uuid => "by its UUID",
            Matched::PciAddress => "by its PCI address",
            Matched::Luid => "by its adapter LUID",
            Matched::OnlyOfVendor => "as the only card of its maker (Vulkan doesn't report its bus)",
            Matched::CpuMode => "the CPU device (test mode)",
        }
    }
}

/// NVML's UUID string (`GPU-` and 32 hex digits with dashes) as Vulkan's 32 hex
/// digits.
pub fn nvml_uuid_hex(s: &str) -> Option<String> {
    let hex: String = s.trim().strip_prefix("GPU-")?.chars().filter(|c| *c != '-').collect();
    (hex.len() == 32 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| hex.to_ascii_lowercase())
}

/// Bytes as lower-case hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Picks the device for `card` from `devices`, or says why not.
pub fn pick(card: &CardIdentity, devices: &[VkDevice], cpu_mode: bool) -> Result<(usize, Matched), String> {
    if cpu_mode {
        let cpus: Vec<&VkDevice> = devices.iter().filter(|d| d.kind == DeviceType::Cpu).collect();
        return match cpus.as_slice() {
            [one] => Ok((one.index, Matched::CpuMode)),
            [] => Err("no CPU Vulkan device (lavapipe) is installed".into()),
            _ => Err("several CPU Vulkan devices: can't tell which".into()),
        };
    }
    let real: Vec<&VkDevice> = devices.iter().filter(|d| d.kind != DeviceType::Cpu).collect();
    let vendor_ok = |d: &VkDevice| card.vendor == 0 || d.vendor_id == card.vendor;
    if let Some(want) = card.nvml_uuid.as_deref().and_then(nvml_uuid_hex)
        && let Some(d) = real.iter().find(|d| d.uuid.eq_ignore_ascii_case(&want) && vendor_ok(d))
    {
        return Ok((d.index, Matched::Uuid));
    }
    if let Some(p) = card.pci {
        let at: Vec<&&VkDevice> = real.iter().filter(|d| d.pci.is_some_and(|q| q.same(&p))).collect();
        match at.as_slice() {
            [d] if vendor_ok(d) => return Ok((d.index, Matched::PciAddress)),
            [d] => {
                return Err(format!(
                    "the Vulkan device at {p} is {} (vendor {:04x}), not this card",
                    d.name, d.vendor_id
                ));
            }
            [] => {}
            _ => return Err(format!("several Vulkan devices report {p}")),
        }
    }
    if let Some(l) = &card.luid
        && let Some(d) = real.iter().find(|d| d.luid.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(l)))
    {
        return Ok((d.index, Matched::Luid));
    }
    if card.vendor == 0 {
        return Err("Candela doesn't know this card's maker, so it can't tell which Vulkan device it is".into());
    }
    let same_vendor: Vec<&&VkDevice> = real.iter().filter(|d| d.vendor_id == card.vendor).collect();
    // NVIDIA's UUID is the same in Vulkan and NVML: a different one is another card.
    let uuid_says_no = card.vendor == 0x10de && card.nvml_uuid.is_some();
    match same_vendor.as_slice() {
        [] => Err("Vulkan sees no device of this card's maker (is its Vulkan driver installed?)".into()),
        [d] if d.pci.is_none() && !uuid_says_no => Ok((d.index, Matched::OnlyOfVendor)),
        [d] if d.pci.is_some() => Err(format!(
            "the only Vulkan device of this maker is at {}, not where Candela reads the card",
            d.pci.map(|p| p.to_string()).unwrap_or_default()
        )),
        _ => Err("Vulkan sees several devices of this maker and none matches this card for sure; Candela won't guess".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This machine's devices (description 13.1).
    fn machine() -> Vec<VkDevice> {
        let nv = |index, uuid: &str, dev| VkDevice {
            index,
            name: "NVIDIA GeForce RTX 3090".into(),
            vendor_id: 0x10de,
            device_id: 0x2204,
            kind: DeviceType::Discrete,
            api_version: "1.4.0".into(),
            uuid: uuid.into(),
            luid: None,
            pci: Some(PciAddr { domain: 0, bus: 0, device: dev, function: Some(0) }),
            driver_id: Some(4),
            driver_name: Some("NVIDIA".into()),
            driver_info: Some("595.112.07".into()),
            fault_ext: true,
            budget_ext: true,
        };
        vec![
            nv(0, "a1b2c3d40102030405060708090a0b0c", 0x1b),
            nv(1, "b5c6d7e81112131415161718191a1b1c", 0x1c),
            VkDevice {
                index: 2,
                name: "llvmpipe (LLVM 20.1.2, 256 bits)".into(),
                vendor_id: 0x10005,
                device_id: 0,
                kind: DeviceType::Cpu,
                api_version: "1.4.0".into(),
                // ASCII "mesa25.2.8-0ubu" and a zero byte.
                uuid: hex(b"mesa25.2.8-0ubu\0"),
                luid: None,
                pci: None,
                driver_id: Some(13),
                driver_name: Some("llvmpipe".into()),
                driver_info: Some("Mesa 25.2.8-0ubuntu0.24.04.5 (LLVM 20.1.2)".into()),
                fault_ext: false,
                budget_ext: true,
            },
        ]
    }

    #[test]
    fn gpu_1_by_its_nvml_bus_and_by_its_uuid() {
        let by_bus = CardIdentity { vendor: 0x10de, pci: PciAddr::parse("00000000:00:1C.0"), ..CardIdentity::default() };
        assert_eq!(pick(&by_bus, &machine(), false), Ok((1, Matched::PciAddress)));
        let by_uuid = CardIdentity {
            vendor: 0x10de,
            nvml_uuid: Some("GPU-b5c6d7e8-1112-1314-1516-1718191a1b1c".into()),
            ..CardIdentity::default()
        };
        assert_eq!(pick(&by_uuid, &machine(), false), Ok((1, Matched::Uuid)));
        // GPU 0 the same way.
        let zero = CardIdentity { vendor: 0x10de, nvml_uuid: Some("GPU-a1b2c3d4-0102-0304-0506-0708090a0b0c".into()), ..CardIdentity::default() };
        assert_eq!(pick(&zero, &machine(), false), Ok((0, Matched::Uuid)));
        assert_eq!(nvml_uuid_hex("GPU-a1b2c3d4-0102-0304-0506-0708090a0b0c").unwrap(), "a1b2c3d40102030405060708090a0b0c");
    }

    #[test]
    fn never_lavapipe_for_a_real_card_and_only_in_cpu_mode() {
        // A card Vulkan doesn't see (a third NVIDIA card's UUID, no bus): refused,
        // never the CPU device or another card.
        let unseen = CardIdentity {
            vendor: 0x10de,
            nvml_uuid: Some("GPU-00000000-0000-0000-0000-000000000000".into()),
            pci: PciAddr::parse("0000:41:00.0"),
            ..CardIdentity::default()
        };
        assert!(pick(&unseen, &machine(), false).is_err());
        // An AMD card on a machine without AMD Vulkan devices.
        let amd = CardIdentity { vendor: 0x1002, pci: PciAddr::parse("0000:03:00.0"), ..CardIdentity::default() };
        assert!(pick(&amd, &machine(), false).is_err());
        for d in machine() {
            let id = CardIdentity { vendor: d.vendor_id, ..CardIdentity::default() };
            if let Ok((i, _)) = pick(&id, &machine(), false) {
                assert_ne!(machine()[i].kind, DeviceType::Cpu);
            }
        }
        // CPU mode: the CPU device whatever the card.
        assert_eq!(pick(&CardIdentity::default(), &machine(), true), Ok((2, Matched::CpuMode)));
        assert!(pick(&CardIdentity::default(), &machine()[..2], true).is_err());
    }

    #[test]
    fn the_only_card_of_its_maker_only_when_its_bus_is_unknown() {
        let mut one = vec![machine()[0].clone()];
        one[0].vendor_id = 0x1002;
        one[0].pci = None;
        let amd = CardIdentity { vendor: 0x1002, pci: PciAddr::parse("0000:03:00.0"), ..CardIdentity::default() };
        assert_eq!(pick(&amd, &one, false), Ok((0, Matched::OnlyOfVendor)));
        // The only one, but at another bus: no.
        one[0].pci = PciAddr::parse("0000:04:00.0");
        assert!(pick(&amd, &one, false).is_err());
        // Two of the maker, no bus: no guessing.
        let mut two = vec![one[0].clone(), one[0].clone()];
        two[1].index = 1;
        two[0].pci = None;
        two[1].pci = None;
        assert!(pick(&amd, &two, false).is_err());
        // A device at the card's address made by someone else: no.
        let mut other = machine();
        other[1].vendor_id = 0x8086;
        let by_bus = CardIdentity { vendor: 0x10de, pci: PciAddr::parse("0000:00:1c.0"), ..CardIdentity::default() };
        assert!(pick(&by_bus, &other, false).is_err());
    }

    #[test]
    fn by_luid_on_windows() {
        let mut d = machine();
        d[0].pci = None;
        d[0].luid = Some("a1b2000000000000".into());
        d[1].pci = None;
        let card = CardIdentity { vendor: 0x10de, luid: Some("A1B2000000000000".into()), ..CardIdentity::default() };
        assert_eq!(pick(&card, &d, false), Ok((0, Matched::Luid)));
    }
}
