//! Which USB device a HID interface belongs to, on Windows (see
//! [`super::physical_key`]). A HID path there names one interface, or one
//! collection of it, and the interfaces of a composite device have paths that
//! share nothing but the ids. Windows' device tree knows: the HID device's parent
//! is the USB device, or one interface of a composite one (`…&MI_01`) whose parent
//! is the USB device. Its instance id is unique while it is plugged in: the serial
//! number when Windows takes that, otherwise a part that names the hub and port.

/// The USB device among a HID device's ancestors (their instance ids, nearest
/// first): the parent when it is a USB device, or the grandparent when the parent
/// is one interface of a composite USB device. HID that isn't on USB (Bluetooth,
/// I²C) has none.
pub(super) fn usb_device_among(mut ancestors: impl Iterator<Item = String>) -> Option<String> {
    let usb = |id: &str| id.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("USB\\"));
    let interface = |id: &str| id.to_ascii_uppercase().contains("&MI_");
    let parent = ancestors.next().filter(|id| usb(id))?;
    if !interface(&parent) {
        return Some(parent);
    }
    ancestors.next().filter(|id| usb(id) && !interface(id))
}

/// The hub among a HID device's ancestors (nearest first): the one right above its
/// USB device ([`usb_device_among`]), a root hub or another hub.
pub(super) fn hub_among(mut ancestors: impl Iterator<Item = String>) -> Option<String> {
    usb_device_among(ancestors.by_ref())?;
    ancestors.next()
}

/// The instance id of the USB device behind the HID interface at `path` (a
/// device interface path, as hidapi lists it), from Windows' device tree. Reads
/// only: nothing is opened.
#[cfg(windows)]
pub(super) fn of_path(path: &std::ffi::CStr) -> Option<String> {
    let node = win::node_of_interface(path)?;
    usb_device_among(win::Ancestors(node))
}

/// The instance id of the hub the USB device behind the HID interface at `path`
/// hangs on ([`hub_among`]). Reads only.
#[cfg(windows)]
pub(super) fn hub_of_path(path: &std::ffi::CStr) -> Option<String> {
    let node = win::node_of_interface(path)?;
    hub_among(win::Ancestors(node))
}

/// The port of its hub the USB device with instance id `device` is on (its address
/// on its bus, which for USB is the port number:
/// <https://learn.microsoft.com/windows-hardware/drivers/ddi/wdm/ns-wdm-_device_capabilities>).
#[cfg(windows)]
pub(super) fn port_of(device: &str) -> Option<u32> {
    win::address(device).filter(|&p| p != 0 && p != u32::MAX)
}

/// The strings of a list as Windows gives them: each ends with a NUL, the list with
/// one more.
fn strings(list: &[u16]) -> impl Iterator<Item = String> {
    list.split(|&c| c == 0).take_while(|s| !s.is_empty()).map(String::from_utf16_lossy)
}

/// The paths of the HID interfaces plugged in now. Reads only: nothing is opened.
#[cfg(windows)]
pub(super) fn interfaces() -> Option<std::collections::BTreeSet<String>> {
    win::hid_interface_list().map(|list| strings(&list).collect())
}

/// The USB devices plugged in now, hubs left out, and the Bluetooth ones with a HID
/// interface (see `plugged.rs`). Reads the device tree only: nothing is opened.
#[cfg(windows)]
pub(super) fn plugged() -> Option<Vec<super::plugged::Plugged>> {
    use super::plugged::{Plugged, ids_in};
    let mut out = Vec::new();
    for id in strings(&win::usb_device_list()?) {
        // A composite device's interfaces are listed beside it.
        let Some((vid, pid)) = ids_in(&id).filter(|_| !id.to_ascii_uppercase().contains("&MI_")) else {
            continue;
        };
        if !win::is_hub(&id) {
            out.push(Plugged { vid, pid, name: win::name_of(&id).unwrap_or_default() });
        }
    }
    for path in interfaces()? {
        let Some((vid, pid)) = ids_in(&path).filter(|_| path.to_ascii_lowercase().contains("vid&")) else {
            continue;
        };
        // A low energy device is above its HID service and has the name it was paired
        // under; of others only the kind is known here ("HID-compliant game controller").
        let node = std::ffi::CString::new(path).ok().and_then(|p| win::node_of_interface(&p));
        let device = node.and_then(|n| win::Ancestors(n).take(3).find(|id| is_bluetooth_device(id)).or_else(|| win::device_id(n)));
        out.push(Plugged { vid, pid, name: device.and_then(|id| win::name_of(&id)).unwrap_or_default() });
    }
    Some(out)
}

/// Whether an instance id is that of a paired Bluetooth device (`BTHENUM\DEV_…`,
/// `BTHLE\DEV_…`), not of a service on it.
#[cfg_attr(not(windows), allow(dead_code))]
fn is_bluetooth_device(id: &str) -> bool {
    let id = id.to_ascii_uppercase();
    id.starts_with(r"BTHENUM\DEV_") || id.starts_with(r"BTHLE\DEV_")
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT,
        CM_Get_DevNode_PropertyW, CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_Get_Device_IDW,
        CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_PropertyW,
        CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_BUFFER_SMALL, CR_SUCCESS, MAX_DEVICE_ID_LEN,
    };
    use windows_sys::Win32::Devices::HumanInterfaceDevice::GUID_DEVINTERFACE_HID;
    use windows_sys::Win32::Devices::Properties::{
        DEVPKEY_Device_Address, DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_DeviceDesc,
        DEVPKEY_Device_FriendlyName, DEVPKEY_Device_InstanceId, DEVPKEY_Device_Service, DEVPROP_TYPE_STRING,
        DEVPROP_TYPE_UINT32, DEVPROPTYPE,
    };
    use windows_sys::Win32::Foundation::DEVPROPKEY;

    /// Room for an instance id and its terminating NUL.
    const ID_LEN: usize = MAX_DEVICE_ID_LEN as usize + 1;

    /// The HID interfaces present now, as a list of strings (see [`super::strings`]).
    pub(super) fn hid_interface_list() -> Option<Vec<u16>> {
        // A device plugged in between the two calls makes the list too long: again.
        for _ in 0..3 {
            let mut len = 0;
            // SAFETY: the pointers point at a constant and a local; no device filter.
            let cr = unsafe {
                CM_Get_Device_Interface_List_SizeW(
                    &mut len,
                    &GUID_DEVINTERFACE_HID,
                    std::ptr::null(),
                    CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
                )
            };
            if cr != CR_SUCCESS {
                return None;
            }
            let mut list = vec![0u16; len as usize];
            // SAFETY: `list` is valid for `len` characters.
            let cr = unsafe {
                CM_Get_Device_Interface_ListW(
                    &GUID_DEVINTERFACE_HID,
                    std::ptr::null(),
                    list.as_mut_ptr(),
                    len,
                    CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
                )
            };
            match cr {
                CR_SUCCESS => return Some(list),
                CR_BUFFER_SMALL => {}
                _ => return None,
            }
        }
        None
    }

    /// The instance ids of what is on USB now, as a list of strings (see [`super::strings`]).
    pub(super) fn usb_device_list() -> Option<Vec<u16>> {
        const USB: [u16; 4] = [b'U' as u16, b'S' as u16, b'B' as u16, 0];
        const PRESENT_ON_USB: u32 = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
        // As above: again when a device came in between the two calls.
        for _ in 0..3 {
            let mut len = 0;
            // SAFETY: the filter is NUL-terminated; `len` is a local.
            if unsafe { CM_Get_Device_ID_List_SizeW(&mut len, USB.as_ptr(), PRESENT_ON_USB) } != CR_SUCCESS {
                return None;
            }
            let mut list = vec![0u16; len as usize];
            // SAFETY: as above; `list` is valid for `len` characters.
            match unsafe { CM_Get_Device_ID_ListW(USB.as_ptr(), list.as_mut_ptr(), len, PRESENT_ON_USB) } {
                CR_SUCCESS => return Some(list),
                CR_BUFFER_SMALL => {}
                _ => return None,
            }
        }
        None
    }

    /// A text Windows keeps about the device with instance id `id`, while it is there.
    fn text(id: &str, key: &DEVPROPKEY) -> Option<String> {
        let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
        let mut node = 0;
        // SAFETY: `wide` is NUL-terminated; `node` is a local.
        if unsafe { CM_Locate_DevNodeW(&mut node, wide.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
            return None;
        }
        let mut buf = [0u16; 256];
        let (mut size, mut kind): (u32, DEVPROPTYPE) = (size_of_val(&buf) as u32, 0);
        // SAFETY: `buf` is valid for `size` bytes; the other pointers are a constant and locals.
        let cr = unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, buf.as_mut_ptr().cast(), &mut size, 0) };
        if cr != CR_SUCCESS || kind != DEVPROP_TYPE_STRING {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len])).filter(|s| !s.trim().is_empty())
    }

    /// What the device calls itself, else what Windows calls it.
    pub(super) fn name_of(id: &str) -> Option<String> {
        [&DEVPKEY_Device_BusReportedDeviceDesc, &DEVPKEY_Device_FriendlyName, &DEVPKEY_Device_DeviceDesc]
            .into_iter()
            .find_map(|key| text(id, key))
    }

    /// Whether a USB device is a hub, by the driver Windows gave it.
    pub(super) fn is_hub(id: &str) -> bool {
        text(id, &DEVPKEY_Device_Service).is_some_and(|s| s.to_ascii_lowercase().starts_with("usbhub"))
    }

    /// The device node of the device a device interface belongs to.
    pub(super) fn node_of_interface(path: &std::ffi::CStr) -> Option<u32> {
        let wide: Vec<u16> = path
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut id = [0u16; ID_LEN];
        // The last character stays NUL whatever comes back.
        let mut size = ((ID_LEN - 1) * 2) as u32;
        let mut kind: DEVPROPTYPE = 0;
        // SAFETY: `wide` is NUL-terminated, `id` is valid for `size` bytes, and the
        // other pointers point at locals that outlive the call.
        let cr = unsafe {
            CM_Get_Device_Interface_PropertyW(
                wide.as_ptr(),
                &DEVPKEY_Device_InstanceId,
                &mut kind,
                id.as_mut_ptr().cast(),
                &mut size,
                0,
            )
        };
        if cr != CR_SUCCESS || kind != DEVPROP_TYPE_STRING {
            return None;
        }
        let mut node = 0;
        // SAFETY: `id` is NUL-terminated (its last element is never written).
        let cr = unsafe { CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) };
        (cr == CR_SUCCESS).then_some(node)
    }

    /// The address on its bus of the device with instance id `id`, while it is there.
    pub(super) fn address(id: &str) -> Option<u32> {
        let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
        let mut node = 0;
        // SAFETY: `wide` is NUL-terminated; `node` is a local.
        if unsafe { CM_Locate_DevNodeW(&mut node, wide.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
            return None;
        }
        let (mut v, mut size, mut kind): (u32, u32, DEVPROPTYPE) = (0, 4, 0);
        // SAFETY: `v` is 4 bytes, as `size` says; the other pointers are locals.
        let cr = unsafe {
            CM_Get_DevNode_PropertyW(node, &DEVPKEY_Device_Address, &mut kind, (&raw mut v).cast(), &mut size, 0)
        };
        (cr == CR_SUCCESS && kind == DEVPROP_TYPE_UINT32 && size == 4).then_some(v)
    }

    /// The instance id of a device node.
    pub(super) fn device_id(node: u32) -> Option<String> {
        let mut id = [0u16; ID_LEN];
        // SAFETY: `id` is valid for `ID_LEN` characters.
        let cr = unsafe { CM_Get_Device_IDW(node, id.as_mut_ptr(), ID_LEN as u32, 0) };
        if cr != CR_SUCCESS {
            return None;
        }
        let len = id.iter().position(|&c| c == 0).unwrap_or(ID_LEN);
        Some(String::from_utf16_lossy(&id[..len]))
    }

    /// A device node's ancestors' instance ids, nearest first.
    pub(super) struct Ancestors(pub(super) u32);

    impl Iterator for Ancestors {
        type Item = String;

        fn next(&mut self) -> Option<String> {
            let mut parent = 0;
            // SAFETY: `parent` is a local that outlives the call.
            if unsafe { CM_Get_Parent(&mut parent, self.0, 0) } != CR_SUCCESS {
                return None;
            }
            self.0 = parent;
            device_id(parent)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{hub_among, strings, usb_device_among};

    fn among(ids: &[&str]) -> Option<String> {
        usb_device_among(ids.iter().map(|s| s.to_string()))
    }

    #[test]
    fn the_usb_device_is_the_parent_or_the_composite_device_above_it() {
        // A device with one interface: the parent.
        assert_eq!(
            among(&[r"USB\VID_1B1C&PID_0C1A\0123456789ABCDEF", r"USB\ROOT_HUB30\4&1A2B3C4D&0&0"]).as_deref(),
            Some(r"USB\VID_1B1C&PID_0C1A\0123456789ABCDEF")
        );
        // One interface of a composite device (a UNI HUB SL-INF's interface 1): the
        // device above it, named by its port when the serial isn't its own.
        assert_eq!(
            among(&[r"USB\VID_0CF2&PID_A102&MI_01\7&2B3C4D5E&0&0001", r"USB\VID_0CF2&PID_A102\6&2E1C8B4&0&3"])
                .as_deref(),
            Some(r"USB\VID_0CF2&PID_A102\6&2E1C8B4&0&3")
        );
        assert_eq!(
            among(&[r"usb\vid_0cf2&pid_a102&mi_01\7&2b3c4d5e&0&0001", r"usb\vid_0cf2&pid_a102\x"]).as_deref(),
            Some(r"usb\vid_0cf2&pid_a102\x")
        );
        // Bluetooth and I²C HID: no USB device, even when the radio above is on USB.
        assert_eq!(among(&[r"BTHENUM\{00001124-0000-1000-8000-00805F9B34FB}_VID&0002046D_PID&B023\8&1&0", r"USB\VID_8087&PID_0029\5&1&0&10"]), None);
        assert_eq!(among(&[r"ACPI\PNP0C50\1", r"PCI\VEN_8086"]), None);
        // A tree that ends, or an interface node without its device: none.
        assert_eq!(among(&[]), None);
        assert_eq!(among(&[r"USB\VID_0CF2&PID_A102&MI_01\7&1&0&1"]), None);
        assert_eq!(among(&[r"USB\VID_0CF2&PID_A102&MI_01\7&1&0&1", r"USB\VID_0CF2&PID_A102&MI_00\7&1&0&0"]), None);
    }

    #[test]
    fn a_paired_bluetooth_device_is_told_from_its_services() {
        assert!(super::is_bluetooth_device(r"BTHENUM\DEV_A1B2C3D4E5F6\8&1&0&BLUETOOTHDEVICE_A1B2C3D4E5F6"));
        assert!(super::is_bluetooth_device(r"BTHLE\Dev_a1b2c3d4e5f6\8&1&0&a1b2c3d4e5f6"));
        assert!(!super::is_bluetooth_device(r"BTHENUM\{00001124-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&05C4\8&1&0"));
        assert!(!super::is_bluetooth_device(r"USB\VID_8087&PID_0029\5&1&0&10"));
    }

    #[test]
    fn a_list_of_strings_ends_at_its_second_nul() {
        let list = |s: &str| strings(&s.encode_utf16().collect::<Vec<_>>()).collect::<Vec<_>>();
        assert_eq!(list("\\\\?\\hid#a\0\\\\?\\hid#b\0\0old\0"), [r"\\?\hid#a", r"\\?\hid#b"]);
        assert!(list("\0\0").is_empty() && list("").is_empty());
    }

    #[test]
    fn the_hub_is_the_one_above_the_usb_device() {
        let hub = |ids: &[&str]| hub_among(ids.iter().map(|s| s.to_string()));
        // An LCD module, one interface: its USB device, then the hub.
        assert_eq!(
            hub(&[r"USB\VID_1B1C&PID_0C33\1234567890123", r"USB\VID_05E3&PID_0608\5&1A&0&4", r"USB\ROOT_HUB30\4&1&0&0"]).as_deref(),
            Some(r"USB\VID_05E3&PID_0608\5&1A&0&4")
        );
        // A controller's interface 0 of two: the composite device, then the hub.
        assert_eq!(
            hub(&[r"USB\VID_1B1C&PID_0C1C&MI_00\7&1&0&0000", r"USB\VID_1B1C&PID_0C1C\0123", r"USB\VID_05E3&PID_0608\5&1A&0&4"]).as_deref(),
            Some(r"USB\VID_05E3&PID_0608\5&1A&0&4")
        );
        // No USB device, or nothing above it.
        assert_eq!(hub(&[r"ACPI\PNP0C50\1", r"PCI\VEN_8086"]), None);
        assert_eq!(hub(&[r"USB\VID_1B1C&PID_0C33\1"]), None);
    }
}
