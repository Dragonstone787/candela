//! The microphones' interface 0 when it has no hidraw node on Linux (section
//! 3.1): each feature report goes out as a USB control transfer, a HID
//! SET_REPORT request on interface 0. Only interface 0 is claimed, and no kernel
//! driver is detached from it or any other interface.
//!
//! Whether interface 0 has a hidraw node follows from its endpoints (open
//! question 7): the kernel's HID driver takes an interface only with an interrupt
//! IN endpoint. They are read from sysfs, without opening the device.
//!
//! The microphone is found through hidapi's list like every HID device, so only
//! when some interface of its lighting device has a hidraw node; one with none
//! at all isn't found (open question 28).

/// Section 8: control transfers to the QuadCast S time out after a second.
#[cfg(any(target_os = "linux", test))]
pub(super) const CONTROL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(1);

/// A HID SET_REPORT request for a feature report, as section 3.1 gives it:
/// request type 21 (class, to an interface), request 09, value 03 then the report
/// id, index the interface, the report without its id as data.
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SetReport {
    pub request_type: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
    pub data: Vec<u8>,
}

#[cfg(any(target_os = "linux", test))]
impl SetReport {
    /// The request for `report`, a hidapi buffer (its byte 0 the report id), to
    /// `interface`.
    pub fn feature(interface: u8, report: &[u8]) -> Option<Self> {
        let (&id, data) = report.split_first()?;
        Some(Self {
            request_type: 0x21,
            request: 0x09,
            value: 0x0300 | u16::from(id),
            index: u16::from(interface),
            data: data.to_vec(),
        })
    }

    /// The setup packet, as it goes on the wire (the tests compare it with
    /// section 12's G3).
    #[cfg(test)]
    pub fn setup(&self) -> [u8; 8] {
        let [v0, v1] = self.value.to_le_bytes();
        let [i0, i1] = self.index.to_le_bytes();
        let [l0, l1] = (self.data.len() as u16).to_le_bytes();
        [self.request_type, self.request, v0, v1, i0, i1, l0, l1]
    }
}

/// Whether an interface with these endpoints (type and direction, as sysfs
/// writes them) has an interrupt IN endpoint.
#[cfg(any(target_os = "linux", test))]
pub(super) fn interrupt_in<'a>(endpoints: impl IntoIterator<Item = (&'a str, &'a str)>) -> bool {
    endpoints
        .into_iter()
        .any(|(kind, dir)| kind.trim() == "Interrupt" && dir.trim() == "in")
}

#[cfg(target_os = "linux")]
pub(super) use linux::{UsbLink, interface0_interrupt_in};

#[cfg(target_os = "linux")]
mod linux {
    use super::{CONTROL_TIMEOUT, SetReport, interrupt_in};
    use crate::hid_util::HidIo;
    use candela_core::{DeviceError, DeviceResult};
    use nusb::MaybeFuture;
    use nusb::transfer::{ControlOut, ControlType, Recipient, TransferError};
    use std::path::{Path, PathBuf};

    /// The USB device a hidraw node (`/dev/hidrawN`) belongs to, as its sysfs
    /// directory.
    fn usb_dir(hidraw: &str) -> Option<PathBuf> {
        let node = hidraw.strip_prefix("/dev/")?;
        let dev = std::fs::canonicalize(format!("/sys/class/hidraw/{node}/device")).ok()?;
        // …/1-4.2/1-4.2:1.1/0003:03F0:0F8B.0005: the interface, then the device.
        Some(dev.parent()?.parent()?.to_path_buf())
    }

    /// The sysfs directory of interface `number` of the USB device at `usb`.
    fn interface_dir(usb: &Path, number: u8) -> Option<PathBuf> {
        let name = usb.file_name()?.to_str()?.to_string();
        std::fs::read_dir(usb).ok()?.flatten().find_map(|e| {
            let file = e.file_name();
            let file = file.to_str()?;
            let n = std::fs::read_to_string(e.path().join("bInterfaceNumber")).ok()?;
            (file.starts_with(&format!("{name}:"))
                && u8::from_str_radix(n.trim(), 16).ok() == Some(number))
            .then(|| e.path())
        })
    }

    /// Whether interface 0 of the USB device behind the hidraw node `hidraw`
    /// has an interrupt IN endpoint; `None` when sysfs doesn't tell.
    pub fn interface0_interrupt_in(hidraw: &str) -> Option<bool> {
        let iface = interface_dir(&usb_dir(hidraw)?, 0)?;
        let mut eps: Vec<(String, String)> = Vec::new();
        for e in std::fs::read_dir(&iface).ok()?.flatten() {
            if !e.file_name().to_str().is_some_and(|n| n.starts_with("ep_")) {
                continue;
            }
            let read = |f: &str| std::fs::read_to_string(e.path().join(f)).unwrap_or_default();
            eps.push((read("type"), read("direction")));
        }
        Some(interrupt_in(
            eps.iter().map(|(t, d)| (t.as_str(), d.as_str())),
        ))
    }

    /// Interface 0 of a microphone's lighting device, claimed for control
    /// transfers. It only sends feature reports.
    pub struct UsbLink {
        interface: nusb::Interface,
    }

    fn transfer_err(e: TransferError) -> DeviceError {
        match e {
            TransferError::Cancelled => DeviceError::Timeout,
            TransferError::Disconnected => DeviceError::Disconnected,
            TransferError::Stall => DeviceError::Protocol("the request was stalled".into()),
            other => DeviceError::Io(other.to_string()),
        }
    }

    impl UsbLink {
        /// Claims interface 0 of the USB device behind `hidraw` (another of its
        /// interfaces), whose ids must be `vid:pid`. Nothing is detached: when a
        /// kernel driver has interface 0, the claim fails and nothing is sent.
        pub fn open(hidraw: &str, vid: u16, pid: u16) -> Result<Self, String> {
            let dir = usb_dir(hidraw).ok_or("its USB device isn't in sysfs")?;
            let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
            let info = nusb::list_devices()
                .wait()
                .map_err(|e| format!("listing USB devices: {e}"))?
                .find(|d| {
                    d.vendor_id() == vid
                        && d.product_id() == pid
                        && std::fs::canonicalize(d.sysfs_path()).is_ok_and(|p| p == dir)
                })
                .ok_or("its USB device isn't listed")?;
            let device = info.open().wait().map_err(|e| match e.kind() {
                nusb::ErrorKind::PermissionDenied => format!(
                    "no permission to open its USB device: install the udev rule in \
                     docs/linux-permissions.md ({e})"
                ),
                _ => format!("opening its USB device: {e}"),
            })?;
            let interface = device
                .claim_interface(0)
                .wait()
                .map_err(|e| match e.kind() {
                    nusb::ErrorKind::Busy => {
                        "interface 0 is in use (a kernel driver or another program has it)"
                            .to_string()
                    }
                    _ => format!("claiming interface 0: {e}"),
                })?;
            Ok(Self { interface })
        }
    }

    impl HidIo for UsbLink {
        fn write(&mut self, _data: &[u8]) -> DeviceResult<usize> {
            Err(DeviceError::Unsupported(
                "output reports on the microphone's control link".into(),
            ))
        }

        fn read_timeout(&mut self, _buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
            // Variant F reads nothing back (section 3.1).
            Err(DeviceError::Timeout)
        }

        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            let req = SetReport::feature(0, data)
                .ok_or_else(|| DeviceError::Protocol("an empty report".into()))?;
            debug_assert_eq!(req.request_type, 0x21);
            self.interface
                .control_out(
                    ControlOut {
                        control_type: ControlType::Class,
                        recipient: Recipient::Interface,
                        request: req.request,
                        value: req.value,
                        index: req.index,
                        data: &req.data,
                    },
                    CONTROL_TIMEOUT,
                )
                .wait()
                .map_err(transfer_err)
        }

        fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
            Err(DeviceError::Unsupported(
                "reading reports on the microphone's control link".into(),
            ))
        }
    }
}
