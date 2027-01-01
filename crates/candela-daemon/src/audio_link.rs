//! Which of Candela's devices a sound device belongs to: a headset's outputs and
//! microphone, a USB microphone. The Audio page shows the device's battery and
//! settings next to its sound, and a headset's ChatMix dial is found this way.
//!
//! - **The sound device's hardware** comes from the sound system
//!   (`candela_audio::Hardware`): its USB ids (Windows: from the endpoint's device
//!   path; Linux: its card's ids) and, on Linux, the USB device it hangs on in
//!   sysfs.
//! - **A Candela device's hardware** comes from where it is connected
//!   (`DeviceInfo::location`): a Windows HID path carries the USB ids
//!   (`\\?\hid#vid_1038&pid_12ad&mi_03#…`); a Linux hidraw node
//!   (`/dev/hidraw3`) leads through sysfs to its USB device and ids; a raw USB
//!   device's place is `usb:<vid>:<pid>:<bus>-<ports>`.
//! - **They match** when they hang on the same USB device (Linux, `usb_port`),
//!   else when exactly one running device has the sound device's USB ids
//!   (`usb_id`); twins of one model with the same ids aren't told apart on
//!   Windows, so neither links. A headset wins over another kind on the same USB
//!   device.
//!
//! Nothing is opened: sysfs is read, and the devices' own state comes from the
//! device list.

use crate::devices::DeviceSnapshot;
use candela_audio::{Hardware, UsbId, hex_id, usb_device_path, usb_id_in};
use candela_core::DeviceKind;
use candela_core::device::Battery;
use serde::Serialize;
use serde_json::{Value, json};

/// One of Candela's devices, with its hardware.
#[derive(Clone, Debug, PartialEq)]
pub struct Owner {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub usb: Option<UsbId>,
    /// Linux: its USB device's folder in sysfs, without `/sys`.
    pub usb_path: Option<String>,
    pub battery: Option<Battery>,
}

/// How a sound device was matched to its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// Both hang on the same USB device (Linux).
    UsbPort,
    /// Only this device has the same USB ids.
    UsbId,
}

/// The USB ids and the USB device of a hidraw interface, from its device folder
/// in sysfs (`…/usb1/1-4/1-4:1.3/0003:1038:12AD.0005`): the last folder names the
/// bus (3 is USB) and the ids. Used on Linux only; built everywhere for its test.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub fn hidraw_hardware(device_dir: &str) -> (Option<UsbId>, Option<String>) {
    let last = device_dir.rsplit('/').next().unwrap_or("");
    let mut parts = last.split([':', '.']);
    let usb = match (parts.next(), parts.next(), parts.next()) {
        (Some("0003"), Some(vid), Some(pid)) => hex_id(vid).zip(hex_id(pid)).map(|(vid, pid)| UsbId { vid, pid }),
        _ => None,
    };
    (usb, usb_device_path(device_dir))
}

/// The USB ids and port of a raw USB device's place, `usb:<vid>:<pid>:<bus>-<ports>`.
pub fn raw_usb_place(location: &str) -> Option<(UsbId, String)> {
    let rest = location.strip_prefix("usb:")?;
    let mut parts = rest.splitn(3, ':');
    let vid = hex_id(parts.next()?)?;
    let pid = hex_id(parts.next()?)?;
    let port = parts.next().filter(|p| !p.is_empty())?;
    Some((UsbId { vid, pid }, port.to_string()))
}

/// The hardware behind a device's place: from the place's text, and on Linux
/// from sysfs.
pub fn place_hardware(location: &str) -> (Option<UsbId>, Option<String>) {
    if let Some((usb, port)) = raw_usb_place(location) {
        return (Some(usb), sysfs_usb_port(&port));
    }
    if let Some(node) = location.strip_prefix("/dev/").filter(|n| n.starts_with("hidraw")) {
        return sysfs_hidraw(node);
    }
    (usb_id_in(location), None)
}

#[cfg(target_os = "linux")]
fn sysfs_hidraw(node: &str) -> (Option<UsbId>, Option<String>) {
    match std::fs::canonicalize(format!("/sys/class/hidraw/{node}/device")) {
        Ok(dir) => hidraw_hardware(&dir.to_string_lossy()),
        Err(_) => (None, None),
    }
}

#[cfg(not(target_os = "linux"))]
fn sysfs_hidraw(_node: &str) -> (Option<UsbId>, Option<String>) {
    (None, None)
}

#[cfg(target_os = "linux")]
fn sysfs_usb_port(port: &str) -> Option<String> {
    if port.contains('/') {
        return None;
    }
    let dir = std::fs::canonicalize(format!("/sys/bus/usb/devices/{port}")).ok()?;
    usb_device_path(&dir.to_string_lossy())
}

#[cfg(not(target_os = "linux"))]
fn sysfs_usb_port(_port: &str) -> Option<String> {
    None
}

/// Candela's devices with their hardware (those whose hardware is unknown left
/// out).
pub fn owners(devices: &[DeviceSnapshot]) -> Vec<Owner> {
    devices
        .iter()
        .filter_map(|d| {
            let (usb, usb_path) = place_hardware(&d.info.location);
            (usb.is_some() || usb_path.is_some()).then(|| Owner {
                id: d.info.id.clone(),
                name: d.info.name.clone(),
                kind: d.info.kind,
                usb,
                usb_path,
                battery: d.battery,
            })
        })
        .collect()
}

/// The one of `list` to link to: a headset first, else the first; `None` when
/// there is none.
fn pick<'a>(list: &[&'a Owner]) -> Option<&'a Owner> {
    list.iter().find(|o| o.kind == DeviceKind::Headset).or(list.first()).copied()
}

/// Candela's device that the sound device with `hw` belongs to, and how it was
/// matched.
pub fn link<'a>(hw: &Hardware, owners: &'a [Owner]) -> Option<(&'a Owner, By)> {
    if let Some(path) = &hw.usb_path {
        let same: Vec<&Owner> = owners.iter().filter(|o| o.usb_path.as_ref() == Some(path)).collect();
        if let Some(o) = pick(&same) {
            return Some((o, By::UsbPort));
        }
    }
    let usb = hw.usb?;
    let same: Vec<&Owner> = owners.iter().filter(|o| o.usb == Some(usb)).collect();
    // Several with the ids are parts of one product only when they are known to
    // hang on the same USB device; otherwise they may be twins, which the ids
    // can't tell apart.
    let one_device = same.windows(2).all(|w| w[0].usb_path.is_some() && w[0].usb_path == w[1].usb_path);
    if !one_device {
        return None;
    }
    pick(&same).map(|o| (o, By::UsbId))
}

/// What the sound devices' lists say of the link: `{"id", "name", "kind",
/// "battery", "by"}`, or null.
pub fn view(hw: &Hardware, owners: &[Owner]) -> Value {
    match link(hw, owners) {
        Some((o, by)) => json!({
            "id": o.id,
            "name": o.name,
            "kind": o.kind,
            "battery": o.battery,
            "by": by,
        }),
        None => Value::Null,
    }
}

/// A sound device as the lists show it, with its link (`linked`).
pub fn device_view(d: &candela_audio::AudioDevice, owners: &[Owner]) -> Value {
    json!({ "id": d.id, "name": d.name, "default": d.default, "bluetooth": d.hardware.bluetooth, "linked": view(&d.hardware, owners) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(id: &str, kind: DeviceKind, usb: Option<(u16, u16)>, path: Option<&str>) -> Owner {
        Owner {
            id: id.into(),
            name: id.into(),
            kind,
            usb: usb.map(|(vid, pid)| UsbId { vid, pid }),
            usb_path: path.map(str::to_string),
            battery: None,
        }
    }

    fn hw(usb: Option<(u16, u16)>, path: Option<&str>) -> Hardware {
        Hardware {
            usb: usb.map(|(vid, pid)| UsbId { vid, pid }),
            usb_path: path.map(str::to_string),
            bluetooth: false,
        }
    }

    const ARCTIS: (u16, u16) = (0x1038, 0x2202);

    #[test]
    fn device_places_name_their_hardware() {
        let (usb, path) = hidraw_hardware("/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4:1.3/0003:1038:2202.0005");
        assert_eq!(usb, Some(UsbId { vid: 0x1038, pid: 0x2202 }));
        assert_eq!(path.as_deref(), Some("/devices/pci0000:00/0000:00:14.0/usb1/1-4"));
        let (usb, path) = hidraw_hardware("/sys/devices/virtual/misc/uhid/0005:046D:B023.0009");
        assert_eq!((usb, path), (None, None), "Bluetooth isn't USB");
        assert_eq!(
            raw_usb_place("usb:0fd9:0070:3-2.1"),
            Some((UsbId { vid: 0x0fd9, pid: 0x0070 }, "3-2.1".to_string()))
        );
        assert_eq!(raw_usb_place("usb:0fd9:0070:"), None);
        assert_eq!(raw_usb_place("/dev/hidraw2"), None);
        let (usb, _) = place_hardware(r"\\?\hid#vid_1038&pid_2202&mi_03#8&1b2e1a3&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}");
        assert_eq!(usb, Some(UsbId { vid: 0x1038, pid: 0x2202 }));
        assert_eq!(place_hardware("192.168.1.20:4223"), (None, None));
    }

    #[test]
    fn the_same_usb_device_links_first() {
        let owners = [
            owner("keyboard", DeviceKind::Keyboard, Some((0x3434, 0x0b10)), Some("/devices/x/usb1/1-2")),
            owner("arctis-hub", DeviceKind::Other, Some(ARCTIS), Some("/devices/x/usb1/1-4")),
            owner("arctis", DeviceKind::Headset, Some(ARCTIS), Some("/devices/x/usb1/1-4")),
        ];
        let (o, by) = link(&hw(Some(ARCTIS), Some("/devices/x/usb1/1-4")), &owners).unwrap();
        assert_eq!((o.id.as_str(), by), ("arctis", By::UsbPort), "the headset wins on its USB device");
        // A card on another USB device with no ids of its own: nothing.
        assert!(link(&hw(None, Some("/devices/x/usb1/1-9")), &owners).is_none());
    }

    #[test]
    fn ids_link_only_when_one_device_has_them() {
        let one = [owner("arctis", DeviceKind::Headset, Some(ARCTIS), None)];
        let (o, by) = link(&hw(Some(ARCTIS), None), &one).unwrap();
        assert_eq!((o.id.as_str(), by), ("arctis", By::UsbId));
        assert!(link(&hw(Some((0x1038, 0x0001)), None), &one).is_none());
        assert!(link(&hw(None, None), &one).is_none(), "a card on the board");
        // Twins on Windows: no place to tell them apart.
        let twins = [
            owner("arctis-a", DeviceKind::Headset, Some(ARCTIS), None),
            owner("arctis-b", DeviceKind::Headset, Some(ARCTIS), None),
        ];
        assert!(link(&hw(Some(ARCTIS), None), &twins).is_none());
        // Twins on Linux, the sound device's port unknown: neither.
        let placed = [
            owner("arctis-a", DeviceKind::Headset, Some(ARCTIS), Some("/devices/x/usb1/1-4")),
            owner("arctis-b", DeviceKind::Headset, Some(ARCTIS), Some("/devices/x/usb1/1-5")),
        ];
        assert!(link(&hw(Some(ARCTIS), None), &placed).is_none());
        assert_eq!(link(&hw(Some(ARCTIS), Some("/devices/x/usb1/1-5")), &placed).unwrap().0.id, "arctis-b");
    }

    #[test]
    fn the_view_names_the_device_and_its_battery() {
        let mut o = owner("arctis", DeviceKind::Headset, Some(ARCTIS), None);
        o.battery = Some(Battery { percent: 80, charging: false });
        let v = view(&hw(Some(ARCTIS), None), &[o]);
        assert_eq!(v["id"], "arctis");
        assert_eq!(v["kind"], "headset");
        assert_eq!(v["by"], "usb_id");
        assert_eq!(v["battery"]["percent"], 80);
        assert_eq!(view(&hw(None, None), &[]), Value::Null);
    }
}
