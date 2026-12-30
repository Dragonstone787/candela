//! Which USB and Bluetooth devices are plugged in, by vendor and product id, for the
//! automatic rules that wait for a device ("the flight stick is there"). From the
//! system's own lists only: no device is opened, nothing is sent to one, and no serial
//! number is read or kept.
//!
//! - **Windows**: the device tree (`usb_tree.rs`): the ids are in the devices' instance
//!   ids and HID paths, the names are what the devices told Windows when they were
//!   plugged in.
//! - **Linux**: sysfs, which the kernel fills when a device is plugged in; Bluetooth
//!   devices from the kernel's HID list.
//! - **macOS**: the USB list of IOKit.
//!
//! Hubs are left out. A wireless device behind a receiver isn't in these lists; its
//! receiver is.

use std::collections::BTreeMap;

/// A model of device that is plugged in (once, however many of it there are).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugged {
    pub vid: u16,
    pub pid: u16,
    /// What the device calls itself; empty when it doesn't say.
    pub name: String,
}

/// The devices plugged in now, by their ids; `None` when the system's list can't be read.
pub fn plugged() -> Option<Vec<Plugged>> {
    Some(merged(listed()?))
}

/// One entry per model, with the first name that says something.
fn merged(list: Vec<Plugged>) -> Vec<Plugged> {
    let mut by_ids: BTreeMap<(u16, u16), String> = BTreeMap::new();
    for d in list {
        let name = by_ids.entry((d.vid, d.pid)).or_default();
        if name.is_empty() {
            *name = tidy(&d.name);
        }
    }
    by_ids.into_iter().map(|((vid, pid), name)| Plugged { vid, pid, name }).collect()
}

/// A name in one line, without what can't be shown.
fn tidy(name: &str) -> String {
    let shown: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    shown.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(128).collect()
}

/// The vendor and product id in one of Windows' instance ids or device paths, in any
/// case: `USB\VID_044F&PID_0402\5&…`, `\\?\hid#vid_044f&pid_0402&mi_00#…`, and for
/// Bluetooth `…_VID&0002054C_PID&05C4\…` (the first four digits say who gave out the
/// vendor's id).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(super) fn ids_in(id: &str) -> Option<(u16, u16)> {
    let id = id.to_ascii_lowercase();
    let after = |tag: &str| -> Option<&str> {
        let rest = &id[id.find(tag)? + tag.len()..];
        // `vid_` on USB, `vid&` on Bluetooth.
        let rest = rest.strip_prefix(['_', '&'])?;
        Some(&rest[..rest.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(rest.len())])
    };
    let last4 = |digits: &str| u16::from_str_radix(digits.get(digits.len().checked_sub(4)?..)?, 16).ok();
    Some((last4(after("vid")?)?, last4(after("pid")?)?))
}

#[cfg(windows)]
fn listed() -> Option<Vec<Plugged>> {
    super::usb_tree::plugged()
}

#[cfg(not(windows))]
fn listed() -> Option<Vec<Plugged>> {
    use nusb::MaybeFuture;
    /// The USB class of hubs, and the vendor id of Linux's root hubs.
    const HUB: u8 = 9;
    const LINUX: u16 = 0x1d6b;
    let usb = nusb::list_devices().wait().ok()?;
    let mut out: Vec<Plugged> = usb
        .filter(|d| d.class() != HUB && d.vendor_id() != LINUX)
        .map(|d| Plugged {
            vid: d.vendor_id(),
            pid: d.product_id(),
            name: d.product_string().or(d.manufacturer_string()).unwrap_or_default().to_string(),
        })
        .collect();
    #[cfg(target_os = "linux")]
    out.extend(bluetooth(std::path::Path::new("/sys/bus/hid/devices")));
    Some(out)
}

/// The Bluetooth devices in the kernel's list of HID devices, whose entries are named
/// `<bus>:<vendor>:<product>.<number>` (bus 5 is Bluetooth).
#[cfg(target_os = "linux")]
fn bluetooth(dir: &std::path::Path) -> Vec<Plugged> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let id = entry.file_name().to_string_lossy().into_owned();
        let hex = |s: &str| u16::from_str_radix(s, 16).ok();
        let mut parts = id.split([':', '.']).map(hex);
        let (Some(Some(5)), Some(Some(vid)), Some(Some(pid))) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let about = std::fs::read_to_string(entry.path().join("uevent")).unwrap_or_default();
        let name = about.lines().find_map(|l| l.strip_prefix("HID_NAME=")).unwrap_or_default();
        out.push(Plugged { vid, pid, name: name.to_string() });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_names_devices_by_their_ids() {
        for (id, want) in [
            (r"USB\VID_044F&PID_0402\5&1A2B3C&0&4", Some((0x044f, 0x0402))),
            (r"USB\VID_3344&PID_8193&MI_01\7&2B3C4D5E&0&0001", Some((0x3344, 0x8193))),
            (r"\\?\hid#vid_044f&pid_0402&mi_00#8&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}", Some((0x044f, 0x0402))),
            // Bluetooth, classic and low energy.
            (r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&05c4#8&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}", Some((0x054c, 0x05c4))),
            (r"BTHLEDevice\{00001812-0000-1000-8000-00805f9b34fb}_Dev_VID&02046d_PID&b023_REV&0011_f0a1\9&1&0&1", Some((0x046d, 0xb023))),
            (r"USB\ROOT_HUB30\4&1A2B3C4D&0&0", None),
            (r"ACPI\PNP0C50\1", None),
            (r"\\?\hid#vid_04&pid_0402", None),
            ("", None),
        ] {
            assert_eq!(ids_in(id), want, "{id}");
        }
    }

    #[test]
    fn a_model_is_listed_once_with_a_name_in_one_line() {
        let d = |pid, name: &str| Plugged { vid: 0x044f, pid, name: name.into() };
        assert_eq!(
            merged(vec![d(0x0404, "Throttle"), d(0x0402, ""), d(0x0402, " Joystick -\tHOTAS\u{0} Warthog "), d(0x0402, "another")]),
            [d(0x0402, "Joystick - HOTAS Warthog"), d(0x0404, "Throttle")]
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn bluetooth_devices_come_from_the_kernels_hid_list() {
        let dir = std::env::temp_dir().join(format!("candela-plugged-{}", std::process::id()));
        for (id, uevent) in [
            ("0005:054C:09CC.0003", "DRIVER=playstation\nHID_ID=0005:0000054C:000009CC\nHID_NAME=Wireless Controller\nHID_UNIQ=aa:bb\n"),
            ("0003:044F:0402.0001", "HID_NAME=on USB\n"),
            ("nonsense", ""),
        ] {
            std::fs::create_dir_all(dir.join(id)).unwrap();
            std::fs::write(dir.join(id).join("uevent"), uevent).unwrap();
        }
        let found = bluetooth(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(found, [Plugged { vid: 0x054c, pid: 0x09cc, name: "Wireless Controller".into() }]);
        assert!(bluetooth(&dir).is_empty(), "no such list");
    }
}
