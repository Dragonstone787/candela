//! Finds hwmon chips and gives each one an id that survives reboots.
//!
//! `hwmonN` numbers change between boots, so a chip is identified by its name
//! plus where it sits, in the style of lm-sensors: `k10temp-pci-00c3`,
//! `nct6799-isa-0290`, `spd5118-i2c-1-51`. USB and HID devices use their serial
//! number (or else their USB port path), NVMe drives their PCI address.

use crate::util::{read_trimmed, sanitize_id};
use std::path::{Path, PathBuf};

/// One hwmon chip as found in sysfs.
#[derive(Debug, Clone)]
pub(super) struct ChipInfo {
    /// The resolved path of that entry; identifies the chip during this boot.
    pub canonical: PathBuf,
    /// The directory holding the attribute files (`hwmonN`, or its `device`
    /// directory for old drivers).
    pub attr_dir: PathBuf,
    /// The chip name from the `name` file, e.g. `k10temp`.
    pub name: String,
    /// Canonical path of the parent device, `None` for virtual chips.
    pub device: Option<PathBuf>,
    /// Bus part of the id, e.g. `pci-00c3`; virtual chips get theirs in [`assign_keys`].
    pub bus: Option<String>,
    /// I²C address for SMBus chips (DIMM sensors).
    pub i2c_addr: Option<u16>,
    /// `HID_NAME` from the uevent of HID devices.
    pub hid_name: Option<String>,
    /// Unique, stable chip id: `<name>-<bus>`.
    pub key: String,
}

/// Lists the `hwmon*` entries of `class_dir` with their resolved paths, sorted.
pub(super) fn list_entries(class_dir: &Path) -> Vec<(PathBuf, PathBuf)> {
    let Ok(dir) = std::fs::read_dir(class_dir) else {
        return Vec::new();
    };
    let mut entries: Vec<(PathBuf, PathBuf)> = dir
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("hwmon"))
        .map(|e| {
            let entry = e.path();
            let canonical = std::fs::canonicalize(&entry).unwrap_or_else(|_| entry.clone());
            (entry, canonical)
        })
        .collect();
    entries.sort_by(|a, b| a.1.cmp(&b.1));
    entries
}

/// Reads one chip's identity. `None` if it has no `name`.
pub(super) fn chip_info(entry: &Path, canonical: &Path) -> Option<ChipInfo> {
    // Old drivers keep their attributes in the device directory.
    let (attr_dir, name) = match read_trimmed(&entry.join("name")) {
        Some(n) => (entry.to_path_buf(), n),
        None => {
            let dev = entry.join("device");
            (dev.clone(), read_trimmed(&dev.join("name"))?)
        }
    };
    let device = std::fs::canonicalize(entry.join("device")).ok();
    let mut info = ChipInfo {
        canonical: canonical.to_path_buf(),
        attr_dir,
        name,
        device: device.clone(),
        bus: None,
        i2c_addr: None,
        hid_name: None,
        key: String::new(),
    };
    if let Some(dev) = device {
        let subsystem = std::fs::read_link(dev.join("subsystem"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
        info.bus = Some(bus_key(&dev, subsystem.as_deref(), &mut info));
    }
    Some(info)
}

/// lm-sensors style bus part for a device: `pci-00c3`, `isa-0290`, `i2c-1-51`, ...
fn bus_key(dev: &Path, subsystem: Option<&str>, info: &mut ChipInfo) -> String {
    let dev_name = dev
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match subsystem {
        Some("pci") => {
            if let Some(addr) = pci_addr(&dev_name) {
                return format!("pci-{addr:04x}");
            }
        }
        Some("platform") | Some("isa") => {
            // "nct6775.656" sits at I/O port 656 = 0x290; "asus-ec-sensors" has none.
            let addr = dev_name
                .rsplit_once('.')
                .and_then(|(_, n)| n.parse::<u32>().ok())
                .unwrap_or(0);
            return format!("isa-{addr:04x}");
        }
        Some("i2c") => {
            if let Some((bus, addr)) = dev_name.split_once('-')
                && let (Ok(bus), Ok(addr)) = (bus.parse::<u32>(), u16::from_str_radix(addr, 16))
            {
                info.i2c_addr = Some(addr);
                return format!("i2c-{bus}-{addr:02x}");
            }
        }
        Some("acpi") => {
            let n = dev_name
                .rsplit_once(':')
                .and_then(|(_, n)| u32::from_str_radix(n, 16).ok())
                .unwrap_or(0);
            return format!("acpi-{n:x}");
        }
        Some("hid") => {
            let uevent = read_trimmed(&dev.join("uevent")).unwrap_or_default();
            let field = |key: &str| {
                uevent.lines().find_map(|l| {
                    l.strip_prefix(key)
                        .and_then(|v| v.strip_prefix('='))
                        .map(|v| v.trim().to_string())
                })
            };
            info.hid_name = field("HID_NAME").filter(|n| !n.is_empty());
            if let Some(serial) = field("HID_UNIQ").filter(|s| is_useful_serial(s)) {
                return format!("hid-{}", sanitize_id(&serial.to_ascii_lowercase()));
            }
            if let Some(port) = usb_port(dev) {
                return format!("usb-{port}");
            }
        }
        Some("usb") => {
            if let Some(usb_dev) = usb_device_dir(dev) {
                if let Some(serial) =
                    read_trimmed(&usb_dev.join("serial")).filter(|s| is_useful_serial(s))
                {
                    return format!("usb-{}", sanitize_id(&serial.to_ascii_lowercase()));
                }
                if let Some(port) = usb_dev.file_name() {
                    return format!("usb-{}", port.to_string_lossy());
                }
            }
        }
        Some("scsi") => return format!("scsi-{}", dev_name.replace(':', "-")),
        _ => {}
    }
    // Class devices such as `nvme0` are numbered at boot: use the PCI device above them.
    if let Some(addr) = dev
        .ancestors()
        .skip(1)
        .find_map(|p| p.file_name().and_then(|n| pci_addr(&n.to_string_lossy())))
    {
        return format!("pci-{addr:04x}");
    }
    let sub = subsystem.unwrap_or("dev");
    format!("{sub}-{}", sanitize_id(&dev_name.to_ascii_lowercase()))
}

/// A serial number that actually tells devices apart.
fn is_useful_serial(s: &str) -> bool {
    s.len() >= 4 && s.chars().any(|c| c != '0')
}

/// Parses `0000:00:18.3` into lm-sensors' packed form `(domain << 16) | (bus << 8) | (dev << 3) | fn`.
fn pci_addr(name: &str) -> Option<u32> {
    let mut parts = name.split(':');
    let domain = u32::from_str_radix(parts.next()?, 16).ok()?;
    let bus = u32::from_str_radix(parts.next()?, 16).ok()?;
    let (dev, func) = parts.next()?.split_once('.')?;
    if parts.next().is_some() || name.len() != 12 {
        return None;
    }
    let dev = u32::from_str_radix(dev, 16).ok()?;
    let func = u32::from_str_radix(func, 16).ok()?;
    Some((domain << 16) | (bus << 8) | (dev << 3) | func)
}

/// A USB device directory name like `2-1` or `1-4.3` (bus, then port chain).
fn is_usb_port_name(name: &str) -> bool {
    let Some((bus, ports)) = name.split_once('-') else {
        return false;
    };
    !bus.is_empty()
        && bus.chars().all(|c| c.is_ascii_digit())
        && !ports.is_empty()
        && ports
            .split('.')
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

fn usb_device_dir(dev: &Path) -> Option<&Path> {
    dev.ancestors().find(|p| {
        p.file_name()
            .is_some_and(|n| is_usb_port_name(&n.to_string_lossy()))
    })
}

fn usb_port(dev: &Path) -> Option<String> {
    usb_device_dir(dev)
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
}

/// Gives every chip its final key: virtual chips are numbered per name, and
/// duplicate keys get `-2`, `-3`, ... in path order.
pub(super) fn assign_keys(chips: &mut [ChipInfo]) {
    let mut virtual_counts: Vec<(String, u32)> = Vec::new();
    let mut seen: Vec<String> = Vec::with_capacity(chips.len());
    for chip in chips.iter_mut() {
        let bus = match &chip.bus {
            Some(b) => b.clone(),
            None => {
                let n = match virtual_counts
                    .iter_mut()
                    .find(|(name, _)| *name == chip.name)
                {
                    Some((_, count)) => {
                        *count += 1;
                        *count
                    }
                    None => {
                        virtual_counts.push((chip.name.clone(), 0));
                        0
                    }
                };
                format!("virtual-{n}")
            }
        };
        let base = format!("{}-{bus}", sanitize_id(&chip.name));
        let mut key = base.clone();
        let mut n = 2;
        while seen.contains(&key) {
            key = format!("{base}-{n}");
            n += 1;
        }
        seen.push(key.clone());
        chip.key = key;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pci_addresses() {
        assert_eq!(pci_addr("0000:00:18.3"), Some(0x00c3));
        assert_eq!(pci_addr("0000:03:00.0"), Some(0x0300));
        assert_eq!(pci_addr("0001:c1:00.0"), Some(0x1c100));
        assert_eq!(pci_addr("nvme0"), None);
        assert_eq!(pci_addr("0000:00:18"), None);
    }

    #[test]
    fn recognizes_usb_ports() {
        assert!(is_usb_port_name("2-1"));
        assert!(is_usb_port_name("1-4.3.2"));
        assert!(!is_usb_port_name("2-1:1.0"));
        assert!(!is_usb_port_name("usb2"));
        assert!(!is_usb_port_name("1-0051x"));
    }
}
