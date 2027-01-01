//! Friendly hardware names and channel labels for hwmon chips.

use crate::util::{clean_cpu_name, read_hex, read_trimmed};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Chips whose sensors belong to the CPU package.
pub(super) fn is_cpu_chip(name: &str) -> bool {
    matches!(
        name,
        "k10temp"
            | "coretemp"
            | "zenpower"
            | "zenergy"
            | "k8temp"
            | "fam15h_power"
            | "via_cputemp"
            | "amd_energy"
            | "x86_pkg_temp"
    )
}

/// Super I/O sensor chips on motherboards, e.g. `nct6799` or `it8689`.
pub(super) fn superio_name(name: &str) -> Option<String> {
    let upper = name.to_ascii_uppercase();
    let vendor = if name.starts_with("nct") {
        "Nuvoton"
    } else if name.starts_with("it8") {
        "ITE"
    } else if name.starts_with("f71") || name.starts_with("f81") {
        "Fintek"
    } else if name.starts_with("w83") {
        "Winbond"
    } else if name.starts_with("sch56") || name.starts_with("dme1737") {
        "SMSC"
    } else {
        return None;
    };
    // The driver name is the chip model, followed by nothing but digits/letters.
    if !name.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(format!("{vendor} {upper}"))
}

/// Fixed names for chips that are not looked up elsewhere.
fn known_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "asusec" | "asus_ec_sensors" => "Motherboard (ASUS EC)",
        "asus_wmi_sensors" => "Motherboard (ASUS WMI)",
        "gigabyte_wmi" => "Motherboard (Gigabyte WMI)",
        "corsaircpro" => "Corsair Commander Pro",
        "corsairpsu" => "Corsair PSU",
        "nzxtsmart2" => "NZXT RGB & Fan Controller",
        "kraken2" => "NZXT Kraken X",
        "kraken3" | "x53" | "z53" | "kraken2023" | "kraken2023elite" | "kraken2024elite" => {
            "NZXT Kraken"
        }
        "d5next" => "Aquacomputer D5 Next",
        "octo" => "Aquacomputer Octo",
        "quadro" => "Aquacomputer Quadro",
        "farbwerk" | "farbwerk360" => "Aquacomputer Farbwerk",
        "highflownext" => "Aquacomputer High Flow Next",
        "highflow" => "Aquacomputer High Flow",
        "aquaero" => "Aquacomputer Aquaero",
        "leakshield" => "Aquacomputer Leakshield",
        "acpitz" => "ACPI thermal zone",
        "thinkpad" => "ThinkPad EC",
        "dell_smm" => "Dell SMM",
        "applesmc" => "Apple SMC",
        "hp_wmi_sensors" => "HP WMI",
        "cros_ec" => "Chrome EC",
        _ => return None,
    })
}

/// Everything the naming code needs to know about one chip.
pub(super) struct ChipFacts<'a> {
    pub name: &'a str,
    /// Canonical path of the chip's parent device, if it has one.
    pub device: Option<&'a Path>,
    /// I²C address for chips on an SMBus (`spd5118`, `jc42`).
    pub i2c_addr: Option<u16>,
    /// Product name from a HID device's uevent (`HID_NAME`).
    pub hid_name: Option<&'a str>,
}

/// Looks up CPU, drive and GPU names; caches what is expensive to find.
pub(super) struct Names {
    cpuinfo: PathBuf,
    pci_ids: Vec<PathBuf>,
    cpu: Option<Option<String>>,
    pci_db: Option<Option<String>>,
    gpus: HashMap<[u32; 4], String>,
}

impl Names {
    pub(super) fn new(cpuinfo: PathBuf, pci_ids: Vec<PathBuf>) -> Self {
        Self {
            cpuinfo,
            pci_ids,
            cpu: None,
            pci_db: None,
            gpus: HashMap::new(),
        }
    }

    /// The CPU model from `/proc/cpuinfo`, cleaned up.
    pub(super) fn cpu_model(&mut self) -> Option<String> {
        if self.cpu.is_none() {
            let text = read_trimmed(&self.cpuinfo).unwrap_or_default();
            self.cpu = Some(cpu_model_from_cpuinfo(&text));
        }
        self.cpu.clone().flatten()
    }

    /// Frees the PCI id database after a discovery pass.
    pub(super) fn release_pci_db(&mut self) {
        self.pci_db = None;
    }

    fn pci_db(&mut self) -> Option<&str> {
        if self.pci_db.is_none() {
            let text = self
                .pci_ids
                .iter()
                .find_map(|p| std::fs::read_to_string(p).ok());
            self.pci_db = Some(text);
        }
        self.pci_db.as_ref().and_then(|t| t.as_deref())
    }

    fn gpu_name(&mut self, device: &Path) -> String {
        let product = read_trimmed(&device.join("product_name"));
        let ids = [
            read_hex(&device.join("vendor")).unwrap_or(0),
            read_hex(&device.join("device")).unwrap_or(0),
            read_hex(&device.join("subsystem_vendor")).unwrap_or(0),
            read_hex(&device.join("subsystem_device")).unwrap_or(0),
        ];
        if let Some(product) = product {
            return with_vendor(ids[0], &product);
        }
        if let Some(name) = self.gpus.get(&ids) {
            return name.clone();
        }
        let (dev, sub) = match self.pci_db() {
            Some(db) => pci_lookup(db, ids[0], ids[1], ids[2], ids[3]),
            None => (None, None),
        };
        let name = gpu_display_name(ids[0], dev.as_deref(), sub.as_deref());
        self.gpus.insert(ids, name.clone());
        name
    }

    /// The name shown as the reading's hardware, e.g. `"AMD Ryzen 9 7950X3D"`,
    /// `"Samsung SSD 990 PRO 2TB"`, `"DDR5 DIMM 2"` or `"Motherboard (Nuvoton NCT6799)"`.
    pub(super) fn hardware_name(&mut self, chip: &ChipFacts<'_>) -> String {
        let name = chip.name;
        if is_cpu_chip(name) {
            return self.cpu_model().unwrap_or_else(|| "CPU".to_string());
        }
        match name {
            "nvme" => {
                return chip
                    .device
                    .and_then(|d| read_trimmed(&d.join("model")))
                    .unwrap_or_else(|| "NVMe SSD".to_string());
            }
            "drivetemp" => {
                let model = chip.device.and_then(|d| read_trimmed(&d.join("model")));
                let vendor = chip.device.and_then(|d| read_trimmed(&d.join("vendor")));
                return crate::drives::drive_name(vendor.as_deref(), model.as_deref());
            }
            "spd5118" => return format!("DDR5 DIMM {}", dimm_number(chip.i2c_addr, 0x50)),
            "jc42" => return format!("DIMM {}", dimm_number(chip.i2c_addr, 0x18)),
            "amdgpu" | "radeon" | "nouveau" | "i915" | "xe" => {
                return match chip.device {
                    Some(d) => self.gpu_name(d),
                    None => "GPU".to_string(),
                };
            }
            _ => {}
        }
        if name.starts_with("wireview") {
            return "WireView Pro II".to_string();
        }
        if let Some(chip_name) = superio_name(name) {
            return format!("Motherboard ({chip_name})");
        }
        if let Some(known) = known_name(name) {
            return known.to_string();
        }
        if name.starts_with("pch_") {
            return "Intel PCH".to_string();
        }
        if name.starts_with("iwlwifi") {
            return "Wi-Fi adapter (Intel)".to_string();
        }
        if name.starts_with("mt7") {
            return "Wi-Fi adapter (MediaTek)".to_string();
        }
        if name.starts_with("r8169") {
            return "Ethernet adapter (Realtek)".to_string();
        }
        if name.starts_with("BAT") {
            return "Battery".to_string();
        }
        if let Some(hid) = chip.hid_name.filter(|n| !n.is_empty()) {
            return hid.to_string();
        }
        name.to_string()
    }
}

/// `1` for the first DIMM slot address (`0x50` for SPD5118 hubs, `0x18` for JC42
/// sensors), counting up per slot.
fn dimm_number(addr: Option<u16>, first: u16) -> u16 {
    match addr {
        Some(a) if (first..first + 8).contains(&a) => a - first + 1,
        Some(a) => a,
        None => 0,
    }
}

/// The first `model name` line of `/proc/cpuinfo`, cleaned up.
pub(super) fn cpu_model_from_cpuinfo(text: &str) -> Option<String> {
    text.lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == "model name").then(|| value.trim())
        })
        .filter(|v| !v.is_empty())
        .map(clean_cpu_name)
}

fn vendor_short(vendor: u32) -> Option<&'static str> {
    match vendor {
        0x1002 => Some("AMD"),
        0x10de => Some("NVIDIA"),
        0x8086 => Some("Intel"),
        _ => None,
    }
}

fn with_vendor(vendor: u32, name: &str) -> String {
    match vendor_short(vendor) {
        Some(v)
            if !name
                .to_ascii_lowercase()
                .starts_with(&v.to_ascii_lowercase()) =>
        {
            format!("{v} {name}")
        }
        _ => name.to_string(),
    }
}

/// `"Navi 31 [Radeon RX 7900 XT]"` gives `"Radeon RX 7900 XT"`.
fn bracketed(name: &str) -> &str {
    match (name.find('['), name.rfind(']')) {
        (Some(open), Some(close)) if close > open + 1 => name[open + 1..close].trim(),
        _ => name.trim(),
    }
}

/// Builds a GPU name from `pci.ids` entries, preferring the board (subsystem)
/// name when it names a product.
pub(super) fn gpu_display_name(
    vendor: u32,
    device: Option<&str>,
    subsystem: Option<&str>,
) -> String {
    const PRODUCT_WORDS: [&str; 7] = [
        "Radeon", "GeForce", "RTX", "Arc", "Quadro", "Instinct", "FirePro",
    ];
    let sub = subsystem
        .map(bracketed)
        .filter(|s| PRODUCT_WORDS.iter().any(|w| s.contains(w)));
    match sub.or(device.map(bracketed)).filter(|s| !s.is_empty()) {
        Some(name) => with_vendor(vendor, name),
        None => format!("{} GPU", vendor_short(vendor).unwrap_or("Unknown")),
    }
}

/// Looks up a PCI device and its subsystem in the text of a `pci.ids` file.
pub(super) fn pci_lookup(
    db: &str,
    vendor: u32,
    device: u32,
    subvendor: u32,
    subdevice: u32,
) -> (Option<String>, Option<String>) {
    let hex4 = |s: &str| -> Option<u32> {
        let h = s.get(..4)?;
        if h.chars().all(|c| c.is_ascii_hexdigit()) {
            u32::from_str_radix(h, 16).ok()
        } else {
            None
        }
    };
    let mut in_vendor = false;
    let mut device_name: Option<String> = None;
    let mut sub_name: Option<String> = None;
    for line in db.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("\t\t") {
            if device_name.is_some() && sub_name.is_none() {
                let mut parts = rest.splitn(2, "  ");
                let ids = parts.next().unwrap_or("");
                let name = parts.next().unwrap_or("").trim();
                let mut id_parts = ids.split_whitespace();
                let sv = id_parts.next().and_then(hex4);
                let sd = id_parts.next().and_then(hex4);
                if sv == Some(subvendor) && sd == Some(subdevice) && !name.is_empty() {
                    sub_name = Some(name.to_string());
                }
            }
        } else if let Some(rest) = line.strip_prefix('\t') {
            if !in_vendor {
                continue;
            }
            if device_name.is_some() {
                break; // the next device: our device's subsystems are done
            }
            if hex4(rest) == Some(device) {
                device_name = rest.get(4..).map(|n| n.trim().to_string());
            }
        } else {
            if in_vendor {
                break; // the next vendor
            }
            in_vendor = hex4(line) == Some(vendor) && line.as_bytes().get(4) == Some(&b' ');
        }
    }
    (device_name, sub_name)
}

/// Turns driver labels into the wording used across Candela.
pub(super) fn pretty_label(chip: &str, kind: &str, index: u32, raw: Option<&str>) -> String {
    if chip == "corsaircpro" {
        match (kind, index, raw) {
            ("in", 0, None) => return "12V".into(),
            ("in", 1, None) => return "5V".into(),
            ("in", 2, None) => return "3.3V".into(),
            ("temp", n, None) => return format!("Temperature probe {n}"),
            ("pwm", n, None) => return format!("Fan {n} duty"),
            ("fan", n, Some(label)) => {
                // The driver says which kind of fan is connected: "fan2 4pin".
                let detail = label.split_whitespace().nth(1).unwrap_or("");
                return match detail {
                    "4pin" => format!("Fan {n} (4-pin)"),
                    "3pin" => format!("Fan {n} (3-pin)"),
                    _ => format!("Fan {n}"),
                };
            }
            _ => {}
        }
    }
    if chip == "amdgpu" {
        let mapped = match (kind, raw) {
            ("temp", Some("edge")) => Some("Edge"),
            ("temp", Some("junction")) => Some("Junction (hot spot)"),
            ("temp", Some("mem")) => Some("Memory"),
            ("in", Some("vddgfx")) => Some("Core (VDDGFX)"),
            ("in", Some("vddnb")) => Some("SoC (VDDNB)"),
            ("freq", Some("sclk")) => Some("Core clock"),
            ("freq", Some("mclk")) => Some("Memory clock"),
            ("fan", None) => Some("Fan"),
            ("pwm", None) => Some("Fan duty"),
            _ => None,
        };
        if let Some(m) = mapped {
            return m.into();
        }
    }
    if chip.starts_with("wireview") && kind == "pwm" {
        return "Fan duty".into();
    }
    if chip.starts_with("wireview")
        && let Some(label) = raw
    {
        let what = match kind {
            "in" => "voltage",
            "curr" => "current",
            "power" => "power",
            "energy" => "energy",
            _ => "",
        };
        if let Some(pin) = label.strip_prefix("Pin ")
            && !what.is_empty()
        {
            return format!("12V pin {pin} {what}");
        }
        match (kind, label) {
            (_, "Total") if !what.is_empty() => return format!("Total {what}"),
            ("in", "Average") => return "Average voltage".into(),
            ("in", "Vdd") => return "Supply voltage (Vdd)".into(),
            ("temp", "Onboard In") => return "Onboard temperature (in)".into(),
            ("temp", "Onboard Out") => return "Onboard temperature (out)".into(),
            ("temp", "External 1") => return "External temperature 1".into(),
            ("temp", "External 2") => return "External temperature 2".into(),
            _ => {}
        }
    }
    if let Some(label) = raw {
        return label.to_string();
    }
    match kind {
        "temp" => format!("Temperature {index}"),
        "in" => format!("Voltage {index}"),
        "curr" => format!("Current {index}"),
        "power" => format!("Power {index}"),
        "energy" => format!("Energy {index}"),
        "fan" => format!("Fan {index}"),
        "freq" => format!("Frequency {index}"),
        "humidity" => format!("Humidity {index}"),
        "pwm" => format!("PWM {index}"),
        _ => format!("{kind}{index}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DB: &str = "\
# comment
1002  Advanced Micro Devices, Inc. [AMD/ATI]
\t164e  Raphael
\t744c  Navi 31 [Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M]
\t\t1002 0e3b  Radeon RX 7900 XTX
\t\t1da2 471e  Nitro+ Radeon RX 7900 XTX Vapor-X
\t7480  Navi 33 [Radeon RX 7600/7600 XT/7700S]
10de  NVIDIA Corporation
\t2204  GA102 [GeForce RTX 3090]
\t\t1043 87b3  GA102 [GeForce RTX 3090 ROG Strix]
\t2b85  GB202 [GeForce RTX 5090]
C 00  Unclassified device
";

    #[test]
    fn looks_up_pci_names() {
        assert_eq!(
            pci_lookup(DB, 0x1002, 0x744c, 0x1002, 0x0e3b),
            (
                Some("Navi 31 [Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M]".into()),
                Some("Radeon RX 7900 XTX".into())
            )
        );
        assert_eq!(
            pci_lookup(DB, 0x10de, 0x2b85, 0x1043, 0x89e5),
            (Some("GB202 [GeForce RTX 5090]".into()), None)
        );
        assert_eq!(pci_lookup(DB, 0x10de, 0x1111, 0, 0), (None, None));
        assert_eq!(pci_lookup(DB, 0x8086, 0x1111, 0, 0), (None, None));
    }

    #[test]
    fn builds_gpu_names() {
        let (d, s) = pci_lookup(DB, 0x1002, 0x744c, 0x1002, 0x0e3b);
        assert_eq!(
            gpu_display_name(0x1002, d.as_deref(), s.as_deref()),
            "AMD Radeon RX 7900 XTX"
        );
        let (d, s) = pci_lookup(DB, 0x10de, 0x2204, 0x1043, 0x87b3);
        assert_eq!(
            gpu_display_name(0x10de, d.as_deref(), s.as_deref()),
            "NVIDIA GeForce RTX 3090 ROG Strix"
        );
        let (d, s) = pci_lookup(DB, 0x1002, 0x164e, 0x1002, 0x0123);
        assert_eq!(
            gpu_display_name(0x1002, d.as_deref(), s.as_deref()),
            "AMD Raphael"
        );
        assert_eq!(gpu_display_name(0x8086, None, None), "Intel GPU");
    }

    #[test]
    fn reads_cpu_model() {
        let text = "processor\t: 0\nvendor_id\t: AuthenticAMD\nmodel name\t: AMD Ryzen 9 7950X3D 16-Core Processor\n";
        assert_eq!(
            cpu_model_from_cpuinfo(text).as_deref(),
            Some("AMD Ryzen 9 7950X3D")
        );
        assert_eq!(cpu_model_from_cpuinfo("processor : 0\n"), None);
    }

    #[test]
    fn names_superio_and_dimms() {
        assert_eq!(superio_name("nct6799").as_deref(), Some("Nuvoton NCT6799"));
        assert_eq!(superio_name("it8689").as_deref(), Some("ITE IT8689"));
        assert_eq!(superio_name("it87952").as_deref(), Some("ITE IT87952"));
        assert_eq!(superio_name("f71882fg").as_deref(), Some("Fintek F71882FG"));
        assert_eq!(superio_name("k10temp"), None);
        assert_eq!(dimm_number(Some(0x51), 0x50), 2);
        assert_eq!(dimm_number(Some(0x18), 0x18), 1);
    }

    /// Every hwmon name of the kernel's nzxt-kraken3, the 2024 Elite's included (NZXT
    /// description, question 31).
    #[test]
    fn names_every_nzxt_kraken3_chip() {
        for chip in ["kraken3", "x53", "z53", "kraken2023", "kraken2023elite", "kraken2024elite"] {
            assert_eq!(known_name(chip), Some("NZXT Kraken"), "{chip}");
        }
        assert_eq!(known_name("kraken2"), Some("NZXT Kraken X"));
    }

    #[test]
    fn prettifies_labels() {
        assert_eq!(pretty_label("corsaircpro", "in", 0, None), "12V");
        assert_eq!(
            pretty_label("corsaircpro", "fan", 2, Some("fan2 4pin")),
            "Fan 2 (4-pin)"
        );
        assert_eq!(
            pretty_label("corsaircpro", "fan", 3, Some("fan3 other")),
            "Fan 3"
        );
        assert_eq!(pretty_label("corsaircpro", "pwm", 3, None), "Fan 3 duty");
        assert_eq!(pretty_label("wireview", "pwm", 1, None), "Fan duty");
        assert_eq!(
            pretty_label("amdgpu", "temp", 2, Some("junction")),
            "Junction (hot spot)"
        );
        assert_eq!(
            pretty_label("wireview", "curr", 3, Some("Pin 3")),
            "12V pin 3 current"
        );
        assert_eq!(
            pretty_label("wireview", "power", 1, Some("Total")),
            "Total power"
        );
        assert_eq!(
            pretty_label("wireview1", "in", 7, Some("Average")),
            "Average voltage"
        );
        assert_eq!(pretty_label("k10temp", "temp", 1, Some("Tctl")), "Tctl");
        assert_eq!(pretty_label("nct6799", "in", 0, None), "Voltage 0");
        assert_eq!(pretty_label("nct6799", "fan", 2, None), "Fan 2");
    }
}
