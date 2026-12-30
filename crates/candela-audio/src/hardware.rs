//! The hardware behind a sound device, so the service can tell which of
//! Candela's devices (a headset, a USB microphone) it is: its USB vendor and
//! product id, on Linux the USB device it hangs on in sysfs, and whether it is
//! connected by Bluetooth (its sound comes at the rates Bluetooth has).
//!
//! - Windows: an endpoint's device path (the property
//!   `{b3f8fa53-0004-438e-9003-51a46e139bfc},2`, `{1}.USB\VID_1038&PID_12AD&MI_00\…`)
//!   carries the ids; a Bluetooth device's names one of Windows' Bluetooth
//!   enumerators (`{1}.BTHHFENUM\…`, `{1}.BTHENUM\…`, `{1}.BTHLEDevice\…`).
//! - Linux: PipeWire and PulseAudio give a card's `device.vendor.id`,
//!   `device.product.id` and `sysfs.path`; the USB device is the part of that path
//!   up to the device's own folder (`…/usb1/1-4`), which a HID interface of the
//!   same device shares.
//!
//! Only text is read here; nothing is opened.

use serde::Serialize;

/// A USB vendor and product id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct UsbId {
    pub vid: u16,
    pub pid: u16,
}

/// The hardware behind a sound device, as far as it is known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hardware {
    /// Its USB ids, when it is on USB.
    pub usb: Option<UsbId>,
    /// Linux: the USB device's folder in sysfs, without `/sys`
    /// (`/devices/pci0000:00/0000:00:14.0/usb1/1-4`).
    pub usb_path: Option<String>,
    /// Connected by Bluetooth (Windows: by its device path).
    pub bluetooth: bool,
}

impl Hardware {
    pub fn is_empty(&self) -> bool {
        self.usb.is_none() && self.usb_path.is_none()
    }
}

/// Four hex digits after `key` (`VID_`) in `text`, any case.
fn hex_after(text: &str, key: &str) -> Option<u16> {
    let upper = text.to_ascii_uppercase();
    let at = upper.find(key)? + key.len();
    let digits = upper.get(at..at + 4)?;
    u16::from_str_radix(digits, 16).ok()
}

/// The USB ids in a Windows device path or instance id
/// (`USB\VID_1038&PID_12AD&MI_00\…`, `\\?\hid#vid_1038&pid_12ad&mi_03#…`).
pub fn usb_id_in(text: &str) -> Option<UsbId> {
    Some(UsbId {
        vid: hex_after(text, "VID_")?,
        pid: hex_after(text, "PID_")?,
    })
}

/// Whether a Windows device path names a Bluetooth device: its enumerator, the
/// part before the first `\` (after `{1}.` on an endpoint), is one of Windows'
/// Bluetooth ones, which all start with `BTH`.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn bluetooth_in(text: &str) -> bool {
    let t = text.trim();
    let t = match t.strip_prefix('{').and_then(|rest| rest.split_once("}.")) {
        Some((_, rest)) => rest,
        None => t,
    };
    t.split('\\').next().is_some_and(|e| e.len() >= 3 && e[..3].eq_ignore_ascii_case("BTH"))
}

/// An id written as hex, with or without `0x` (`"0x1038"`, `"12ad"`).
pub fn hex_id(text: &str) -> Option<u16> {
    let t = text.trim();
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    if t.is_empty() || t.len() > 4 {
        return None;
    }
    u16::from_str_radix(t, 16).ok()
}

/// Whether a sysfs folder name names a USB device by its port (`1-4`, `3-1.2.4`),
/// not one of its interfaces (`1-4:1.0`) or a root hub (`usb1`).
fn is_usb_port(name: &str) -> bool {
    let Some((bus, chain)) = name.split_once('-') else {
        return false;
    };
    !bus.is_empty()
        && bus.bytes().all(|b| b.is_ascii_digit())
        && !chain.is_empty()
        && chain.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && !chain.starts_with('.')
        && !chain.ends_with('.')
}

/// The USB device a sysfs path belongs to: the path up to the last folder that
/// names a USB device by its port, without a leading `/sys`. `None` when the path
/// has no USB device in it (a card on the motherboard).
///
/// `/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4:1.3/0003:1038:12AD.0005`
/// → `/devices/pci0000:00/0000:00:14.0/usb1/1-4`.
pub fn usb_device_path(sysfs: &str) -> Option<String> {
    let path = sysfs.strip_prefix("/sys").unwrap_or(sysfs);
    let mut end = None;
    let mut at = 0;
    for part in path.split('/') {
        at += part.len();
        if is_usb_port(part) {
            end = Some(at);
        }
        at += 1;
    }
    let end = end?;
    let out = &path[..end];
    Some(if out.starts_with('/') { out.to_string() } else { format!("/{out}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_ids_come_out_of_windows_paths() {
        let id = |vid, pid| Some(UsbId { vid, pid });
        assert_eq!(usb_id_in(r"{1}.USB\VID_1038&PID_12AD&MI_00\7&2a7b6b2&0&0000"), id(0x1038, 0x12ad));
        assert_eq!(
            usb_id_in(r"\\?\hid#vid_0951&pid_16c4&mi_03&col02#8&1b2e1a3&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}"),
            id(0x0951, 0x16c4)
        );
        assert_eq!(usb_id_in(r"HDAUDIO\FUNC_01&VEN_10EC&DEV_0887"), None, "a card on the board");
        assert_eq!(usb_id_in("VID_12"), None, "too short");
    }

    #[test]
    fn bluetooth_devices_are_told_by_their_path() {
        assert!(bluetooth_in(r"{1}.BTHHFENUM\BthHFPAudio\8&2f2a9b1&0&97"));
        assert!(bluetooth_in(r"{1}.BTHENUM\{0000111e-0000-1000-8000-00805f9b34fb}_VID&000104c4_PID&0000\7&1a2b3c4d&0&0"));
        assert!(bluetooth_in(r"{1}.BTHLEDevice\{0000184e-0000-1000-8000-00805f9b34fb}_Dev_VID&02054c_PID&0e1f\8&1&0"));
        assert!(!bluetooth_in(r"{1}.USB\VID_1038&PID_12AD&MI_00\7&2a7b6b2&0&0000"));
        assert!(!bluetooth_in(r"{1}.HDAUDIO\FUNC_01&VEN_10EC&DEV_0887"));
        assert!(!bluetooth_in(r"{1}.USB\VID_0A12&PID_0001\BTH"), "only the enumerator counts");
        assert!(!bluetooth_in(""));
    }

    #[test]
    fn hex_ids() {
        assert_eq!(hex_id("0x1038"), Some(0x1038));
        assert_eq!(hex_id("12ad"), Some(0x12ad));
        assert_eq!(hex_id(" 0X00ff "), Some(0xff));
        assert_eq!(hex_id(""), None);
        assert_eq!(hex_id("0x"), None);
        assert_eq!(hex_id("0x123456"), None);
        assert_eq!(hex_id("zz"), None);
    }

    #[test]
    fn the_usb_device_of_a_sysfs_path() {
        let hid = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4:1.3/0003:1038:12AD.0005";
        let card = "/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4:1.0/sound/card2";
        let want = Some("/devices/pci0000:00/0000:00:14.0/usb1/1-4".to_string());
        assert_eq!(usb_device_path(hid), want);
        assert_eq!(usb_device_path(card), want, "the card and the HID interface share it");
        // Behind a hub: the device itself, not the hub.
        assert_eq!(
            usb_device_path("/devices/pci0000:00/0000:00:14.0/usb3/3-1/3-1.2/3-1.2:1.0/sound/card3").as_deref(),
            Some("/devices/pci0000:00/0000:00:14.0/usb3/3-1/3-1.2")
        );
        assert_eq!(usb_device_path("/devices/pci0000:00/0000:00:1f.3/sound/card0"), None, "on the board");
        assert_eq!(usb_device_path("/devices/platform/usb1"), None);
        assert!(!is_usb_port("1-4:1.0") && !is_usb_port("usb1") && !is_usb_port("0000:00:14.0"));
        assert!(is_usb_port("1-4") && is_usb_port("3-1.2.4") && !is_usb_port("1-") && !is_usb_port("1-4."));
    }
}
