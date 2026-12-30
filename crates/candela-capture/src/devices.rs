//! The connected USB devices, from enumeration only: nothing is opened.
//!
//! - Every platform: nusb's device list (ids, strings, bus, address, ports and
//!   interface classes).
//! - Linux: sysfs adds each device's raw descriptors (`descriptors`, with the
//!   endpoints) and its HID report descriptors (`report_descriptor`), files anyone
//!   may read.
//! - Windows: hidapi's enumeration adds the HID top-level collections (usage page
//!   and usage) of each interface, as the drivers' device search reads them.

use crate::format::{CaptureDevice, Descriptors, Interface};
use crate::{privacy, session, usb};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Largest descriptor file read from sysfs.
const MAX_DESCRIPTORS: u64 = 64 * 1024;

/// A connected USB device.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct UsbDevice {
    /// What chooses it for a capture: `"0cf2:a102@001-4.2"` (ids, bus and ports).
    pub id: String,
    #[serde(with = "crate::hex::serde_id")]
    pub vid: u16,
    #[serde(with = "crate::hex::serde_id")]
    pub pid: u16,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    /// The bus as the system names it (`"001"`, `"PCIROOT(0)#PCI(1400)#USBROOT(0)"`).
    pub bus: String,
    /// Linux's bus number (usbmon's), 0 elsewhere.
    pub busnum: u16,
    pub address: u8,
    /// Port numbers from the root hub down.
    pub ports: Vec<u8>,
    pub class: u8,
    pub speed: Option<String>,
    pub interfaces: Vec<Interface>,
    #[serde(skip_serializing_if = "Descriptors::is_empty")]
    pub descriptors: Descriptors,
    /// Linux: the device's sysfs directory.
    #[serde(skip)]
    pub sysfs: Option<PathBuf>,
}

impl UsbDevice {
    /// The ports as text: `"4.2"`.
    pub fn location(&self) -> String {
        self.ports
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(".")
    }

    /// A keyboard or mouse (`None`: its interfaces are unknown).
    pub fn private_input(&self) -> Option<bool> {
        privacy::private_device(&self.interfaces)
    }

    /// The device as a capture document holds it (names come from the caller).
    pub fn capture_device(&self) -> CaptureDevice {
        let mut d = CaptureDevice {
            vid: self.vid,
            pid: self.pid,
            name: self.product.clone().unwrap_or_default(),
            vendor: self.manufacturer.clone().unwrap_or_default(),
            manufacturer: self.manufacturer.clone(),
            product: self.product.clone(),
            location: (!self.ports.is_empty()).then(|| self.location()),
            interfaces: self.interfaces.clone(),
            descriptors: self.descriptors.clone(),
            ..Default::default()
        };
        d.private_input = privacy::private_device(&d.interfaces).unwrap_or(false);
        d
    }
}

/// `"0cf2:a102@001-4.2"`; the bus with runs of other characters as `_`.
pub fn device_id(vid: u16, pid: u16, bus: &str, ports: &[u8]) -> String {
    let mut b = String::new();
    for c in bus.chars() {
        if c.is_ascii_alphanumeric() {
            b.push(c);
        } else if !b.ends_with('_') {
            b.push('_');
        }
    }
    let b = b.trim_matches('_');
    let ports: Vec<String> = ports.iter().map(u8::to_string).collect();
    format!("{vid:04x}:{pid:04x}@{b}-{}", ports.join("."))
}

/// Whether a listed device is one to offer: not a hub (root hubs included).
fn offered(class: u8, vid: u16) -> bool {
    class != usb::CLASS_HUB && vid != 0x1d6b
}

/// The connected USB devices (hubs left out), from enumeration only.
pub fn list() -> Result<Vec<UsbDevice>, String> {
    use nusb::MaybeFuture;
    let infos = nusb::list_devices()
        .wait()
        .map_err(|e| format!("listing USB devices: {e}"))?;
    let mut out: Vec<UsbDevice> = infos
        .filter(|d| offered(d.class(), d.vendor_id()))
        .map(|d| {
            let interfaces = d
                .interfaces()
                .map(|i| Interface {
                    number: i.interface_number(),
                    class: i.class(),
                    subclass: i.subclass(),
                    protocol: i.protocol(),
                    ..Default::default()
                })
                .collect();
            #[cfg(target_os = "linux")]
            let (busnum, sysfs) = (u16::from(d.busnum()), Some(d.sysfs_path().to_path_buf()));
            #[cfg(not(target_os = "linux"))]
            let (busnum, sysfs) = (0u16, None);
            let mut dev = UsbDevice {
                id: device_id(d.vendor_id(), d.product_id(), d.bus_id(), d.port_chain()),
                vid: d.vendor_id(),
                pid: d.product_id(),
                manufacturer: d.manufacturer_string().map(str::to_string),
                product: d.product_string().map(str::to_string),
                bus: d.bus_id().to_string(),
                busnum,
                address: d.device_address(),
                ports: d.port_chain().to_vec(),
                class: d.class(),
                speed: d.speed().map(|s| format!("{s:?}").to_lowercase()),
                interfaces,
                descriptors: Descriptors::default(),
                sysfs,
            };
            if let Some(dir) = dev.sysfs.clone() {
                read_sysfs(&dir, &mut dev);
            }
            dev
        })
        .collect();
    #[cfg(windows)]
    add_hid_collections(&mut out);
    out.sort_by(|a, b| (a.bus.as_str(), &a.ports).cmp(&(b.bus.as_str(), &b.ports)));
    Ok(out)
}

fn read_limited(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_DESCRIPTORS)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

fn read_text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
}

/// The configuration descriptor with value `active` among the ones that follow a
/// device descriptor in sysfs's `descriptors` file (the first if none matches).
pub fn active_configuration(descriptors: &[u8], active: Option<u8>) -> Option<Vec<u8>> {
    let mut at = usize::from(*descriptors.first()?).max(18);
    let mut first: Option<Vec<u8>> = None;
    while let Some(total) = descriptors.get(at..).and_then(usb::config_total_length) {
        if total < 9 {
            break;
        }
        let end = (at + total).min(descriptors.len());
        let cfg = descriptors[at..end].to_vec();
        if active.is_none_or(|v| cfg.get(5) == Some(&v)) {
            return Some(cfg);
        }
        first.get_or_insert(cfg);
        at = end;
    }
    first
}

/// Adds what a Linux device's sysfs directory says: its raw descriptors (the
/// interfaces then have their endpoints) and its HID report descriptors. Reads
/// files only.
pub fn read_sysfs(dir: &Path, dev: &mut UsbDevice) {
    let Some(name) = dir.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
        return;
    };
    let mut cd = CaptureDevice {
        interfaces: dev.interfaces.clone(),
        ..Default::default()
    };
    if let Some(raw) = read_limited(&dir.join("descriptors")) {
        if raw.len() >= 18 {
            cd.descriptors.device = Some(raw[..18].to_vec());
        }
        let active = read_text(&dir.join("bConfigurationValue")).and_then(|v| v.parse().ok());
        if let Some(cfg) = active_configuration(&raw, active) {
            session::set_configuration(&mut cd, &cfg);
        }
    }
    // Interface directories: `<name>:<configuration>.<interface>`.
    let prefix = format!("{name}:");
    let Ok(entries) = std::fs::read_dir(dir) else {
        dev.interfaces = cd.interfaces;
        dev.descriptors = cd.descriptors;
        return;
    };
    let mut ifaces: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix))
        })
        .collect();
    ifaces.sort();
    for iface in ifaces {
        let Some(number) = read_text(&iface.join("bInterfaceNumber"))
            .and_then(|n| u8::from_str_radix(&n, 16).ok())
        else {
            continue;
        };
        let Ok(children) = std::fs::read_dir(&iface) else {
            continue;
        };
        for child in children.flatten() {
            let report = child.path().join("report_descriptor");
            if let Some(desc) = report.is_file().then(|| read_limited(&report)).flatten() {
                session::set_report_descriptor(&mut cd, number, &desc);
                break;
            }
        }
    }
    dev.interfaces = cd.interfaces;
    dev.descriptors = cd.descriptors;
}

/// The USB interface a HID device of hidapi's list is, from the number hidapi
/// gives: -1 stands for a device with one interface only, which is interface 0
/// (left out, a keyboard or mouse of that kind would count as neither, and its
/// input would be recorded).
#[cfg_attr(not(windows), allow(dead_code))]
fn hid_interface_number(number: i32) -> Option<u8> {
    if number == -1 { Some(0) } else { u8::try_from(number).ok() }
}

/// Windows: each interface's HID top-level collections, from hidapi's list.
#[cfg(windows)]
fn add_hid_collections(devices: &mut [UsbDevice]) {
    let api = match candela_drivers::hid_util::search::list_all() {
        Ok(api) => api,
        Err(e) => {
            tracing::debug!("listing HID devices: {e}");
            return;
        }
    };
    for info in api.device_list() {
        let Some(number) = hid_interface_number(info.interface_number()) else {
            continue;
        };
        let c = crate::format::Collection {
            page: info.usage_page(),
            usage: info.usage(),
            input_ids: Vec::new(),
        };
        for d in devices
            .iter_mut()
            .filter(|d| d.vid == info.vendor_id() && d.pid == info.product_id())
        {
            let iface = match d.interfaces.iter_mut().position(|i| i.number == number) {
                Some(i) => &mut d.interfaces[i],
                None => {
                    d.interfaces.push(Interface {
                        number,
                        class: usb::CLASS_HID,
                        ..Default::default()
                    });
                    d.interfaces.last_mut().expect("just pushed")
                }
            };
            if !iface.collections.contains(&c) {
                iface.collections.push(c.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(windows))]
    use crate::hid::samples;

    #[test]
    fn a_hid_device_with_one_interface_is_interface_zero() {
        assert_eq!(hid_interface_number(-1), Some(0));
        assert_eq!(hid_interface_number(2), Some(2));
        assert_eq!(hid_interface_number(-2), None);
        assert_eq!(hid_interface_number(300), None);
    }

    #[test]
    fn ids_and_locations() {
        assert_eq!(
            device_id(0x0cf2, 0xa102, "001", &[4, 2]),
            "0cf2:a102@001-4.2"
        );
        assert_eq!(
            device_id(0x1b1c, 0x0c1e, "PCIROOT(0)#PCI(1400)#USBROOT(0)", &[7]),
            "1b1c:0c1e@PCIROOT_0_PCI_1400_USBROOT_0-7"
        );
        let d = UsbDevice {
            ports: vec![4, 2],
            product: Some("UNI HUB".into()),
            ..Default::default()
        };
        assert_eq!(d.location(), "4.2");
        assert_eq!(d.capture_device().location.as_deref(), Some("4.2"));
        assert_eq!(d.private_input(), None);
        assert!(!offered(usb::CLASS_HUB, 0x05e3) && !offered(0, 0x1d6b) && offered(0, 0x0cf2));
    }

    #[test]
    fn configurations_from_a_descriptors_file() {
        let dd = usb::make_device_descriptor(0x1b1c, 0x0c10, 0);
        let one = usb::make_configuration(&[(3, 0, 0, &[0x81, 0x02], 34)]);
        let mut two = usb::make_configuration(&[(0xFF, 0, 0, &[0x83], 0)]);
        two[5] = 2;
        let mut file = dd.clone();
        file.extend(&one);
        file.extend(&two);
        assert_eq!(active_configuration(&file, Some(1)).unwrap(), one);
        assert_eq!(active_configuration(&file, Some(2)).unwrap(), two);
        assert_eq!(
            active_configuration(&file, Some(7)).unwrap(),
            one,
            "the first when none matches"
        );
        assert_eq!(active_configuration(&file, None).unwrap(), one);
        assert!(active_configuration(&dd, Some(1)).is_none());
        assert!(active_configuration(&[], None).is_none());
    }

    /// A sysfs directory as Linux lays it out, in a temporary folder. Not on
    /// Windows: sysfs names have colons, which Windows refuses in file names.
    #[cfg(not(windows))]
    #[test]
    fn sysfs_descriptors_and_report_descriptors() {
        let root =
            std::env::temp_dir().join(format!("candela-capture-sysfs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dev_dir = root.join("2-1");
        let hid_dir = dev_dir.join("2-1:1.0").join("0003:1B1C:0C10.0002");
        std::fs::create_dir_all(&hid_dir).unwrap();
        let mut file = usb::make_device_descriptor(0x1b1c, 0x0c10, 0);
        file.extend(usb::make_configuration(&[(
            3,
            0,
            0,
            &[0x81, 0x02],
            samples::VENDOR.len() as u16,
        )]));
        std::fs::write(dev_dir.join("descriptors"), &file).unwrap();
        std::fs::write(dev_dir.join("bConfigurationValue"), "1\n").unwrap();
        std::fs::write(dev_dir.join("2-1:1.0").join("bInterfaceNumber"), "00\n").unwrap();
        std::fs::write(hid_dir.join("report_descriptor"), samples::VENDOR).unwrap();
        let mut dev = UsbDevice {
            vid: 0x1b1c,
            pid: 0x0c10,
            ..Default::default()
        };
        read_sysfs(&dev_dir, &mut dev);
        assert_eq!(dev.interfaces.len(), 1);
        assert_eq!(dev.interfaces[0].endpoints, [0x81, 0x02]);
        assert_eq!(dev.interfaces[0].collections[0].page, 0xFF00);
        assert_eq!(dev.interfaces[0].report_ids, Some(false));
        assert_eq!(dev.private_input(), Some(false));
        assert!(dev.descriptors.device.is_some() && dev.descriptors.reports.contains_key(&0));
        // A directory with nothing readable leaves the device as it was.
        let mut bare = UsbDevice::default();
        read_sysfs(&root.join("missing"), &mut bare);
        assert_eq!(bare, UsbDevice::default());
        let _ = std::fs::remove_dir_all(&root);
    }
}
