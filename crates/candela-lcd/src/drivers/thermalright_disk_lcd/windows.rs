//! Windows: the screen's disk through SCSI pass-through on the disk's own handle, which
//! needs administrator rights and no other driver.
//!
//! The disk is found in Windows' device tree, by going down from the USB device; no
//! drive letter or disk number is ever looked at. The path it is opened by names this
//! one disk, whichever others there are.

use candela_core::{DeviceError, DeviceResult};

#[cfg(windows)]
pub use win::open;

/// Whether this instance id is that of a USB device with the screen's ids.
fn is_screen(usb: &str) -> bool {
    let (vid, pid) = (super::VID, super::PID);
    let start = format!("USB\\VID_{vid:04X}&PID_{pid:04X}\\");
    usb.to_ascii_uppercase().starts_with(&start)
}

/// The one disk among the instance ids of what hangs on the screen's USB device; `None`
/// while nothing does.
fn the_disk(children: &[String]) -> DeviceResult<Option<&String>> {
    match children {
        [] => Ok(None),
        [one] if one.to_ascii_uppercase().starts_with("USBSTOR\\DISK") => Ok(Some(one)),
        _ => Err(DeviceError::Unsupported(super::NOT_ONE_DISK.into())),
    }
}

#[cfg(windows)]
mod win {
    use super::super::gate::{Block, Disk, Report};
    use super::super::{NOT_ONE_DISK, TIMEOUT};
    use super::{is_screen, the_disk};
    use candela_core::{DeviceError, DeviceResult};
    use std::fs::{File, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Child, CM_Get_Device_IDW,
        CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CM_Get_Sibling,
        CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS, MAX_DEVICE_ID_LEN,
    };
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
    use windows_sys::Win32::Storage::IscsiDisc::{
        IOCTL_SCSI_PASS_THROUGH_DIRECT, SCSI_IOCTL_DATA_IN, SCSI_IOCTL_DATA_OUT,
        SCSI_PASS_THROUGH_DIRECT,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::GUID_DEVINTERFACE_DISK;

    /// Opens the disk behind the USB device; `None` while there is none.
    pub fn open(dev: &nusb::DeviceInfo) -> DeviceResult<Option<Box<dyn Disk>>> {
        let usb = dev.instance_id().to_string_lossy();
        let Some(path) = find(&usb)? else {
            return Ok(None);
        };
        // Shared, so that the disk stays usable for the system.
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&path)
            .map_err(|e| {
                DeviceError::Io(match e.raw_os_error().map(|code| code as u32) {
                    Some(ERROR_ACCESS_DENIED) => "Candela needs administrator rights for it".into(),
                    Some(ERROR_SHARING_VIOLATION) => "another program holds it; quit TRCC".into(),
                    _ => format!("cannot open its disk: {e}"),
                })
            })?;
        if find(&usb)?.as_ref() != Some(&path) {
            return Err(DeviceError::Disconnected);
        }
        Ok(Some(Box::new(PassThrough(file))))
    }

    /// The path of the one disk behind the USB device with this instance id.
    fn find(usb: &str) -> DeviceResult<Option<String>> {
        if !is_screen(usb) {
            return Err(DeviceError::Disconnected);
        }
        let mut node = 0;
        let id = wide(usb);
        // SAFETY: `id` ends with a NUL; `node` is a local that outlives the call.
        let found = unsafe { CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) };
        if found != CR_SUCCESS {
            return Err(DeviceError::Disconnected);
        }
        let children = children(node);
        let Some(disk) = the_disk(&children)? else {
            return Ok(None);
        };
        match disk_paths(disk).as_slice() {
            [] => Ok(None),
            [path] => Ok(Some(path.clone())),
            _ => Err(DeviceError::Unsupported(NOT_ONE_DISK.into())),
        }
    }

    /// The instance ids of what hangs on a device.
    fn children(of: u32) -> Vec<String> {
        let mut out = Vec::new();
        let mut node = 0;
        // SAFETY: `node` is a local that outlives the call.
        let mut more = unsafe { CM_Get_Child(&mut node, of, 0) } == CR_SUCCESS;
        while more {
            let mut id = [0u16; MAX_DEVICE_ID_LEN as usize + 1];
            // SAFETY: `id` has as many characters as the call is told. One that can't be
            // read stays empty, which is no disk's.
            unsafe { CM_Get_Device_IDW(node, id.as_mut_ptr(), id.len() as u32, 0) };
            out.push(strings(&id).next().unwrap_or_default());
            let last = node;
            // SAFETY: as above.
            more = unsafe { CM_Get_Sibling(&mut node, last, 0) } == CR_SUCCESS;
        }
        out
    }

    /// The paths a disk is opened by, as Windows lists them for its instance id.
    fn disk_paths(disk: &str) -> Vec<String> {
        let id = wide(disk);
        let mut len = 0;
        // SAFETY: `id` ends with a NUL; the other pointers are to a constant and a local.
        let sized = unsafe {
            CM_Get_Device_Interface_List_SizeW(
                &mut len,
                &GUID_DEVINTERFACE_DISK,
                id.as_ptr(),
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            )
        };
        let mut list = vec![0u16; len as usize];
        if sized != CR_SUCCESS || list.is_empty() {
            return Vec::new();
        }
        // SAFETY: `list` has as many characters as the call is told, and the rest is as
        // above.
        let read = unsafe {
            CM_Get_Device_Interface_ListW(
                &GUID_DEVINTERFACE_DISK,
                id.as_ptr(),
                list.as_mut_ptr(),
                len,
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            )
        };
        if read != CR_SUCCESS {
            return Vec::new();
        }
        strings(&list).collect()
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// The strings of a list, each of which ends with a NUL, the list with one more.
    fn strings(list: &[u16]) -> impl Iterator<Item = String> {
        list.split(|&c| c == 0)
            .take_while(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
    }

    struct PassThrough(File);

    /// Where the data has to start in memory differs between USB controllers; the start
    /// of a page suits all of them.
    const PAGE: usize = 4096;

    impl Disk for PassThrough {
        fn run(&mut self, mut block: Block<'_>) -> DeviceResult<()> {
            let len = block.data().len();
            let mut room = vec![0u8; len + PAGE];
            let start = room.as_ptr().align_offset(PAGE);
            let data = &mut room[start..start + len];
            data.copy_from_slice(block.data());
            let mut request = SCSI_PASS_THROUGH_DIRECT {
                Length: size_of::<SCSI_PASS_THROUGH_DIRECT>() as u16,
                CdbLength: block.bytes().len() as u8,
                DataIn: if block.reads() {
                    SCSI_IOCTL_DATA_IN
                } else {
                    SCSI_IOCTL_DATA_OUT
                } as u8,
                DataTransferLength: len as u32,
                TimeOutValue: TIMEOUT.as_secs() as u32,
                DataBuffer: data.as_mut_ptr().cast(),
                ..Default::default()
            };
            request.Cdb[..block.bytes().len()].copy_from_slice(block.bytes());
            let size = size_of::<SCSI_PASS_THROUGH_DIRECT>() as u32;
            let at = (&raw mut request).cast();
            let mut returned = 0;
            // SAFETY: the handle is open and not overlapped, so the call returns once the
            // disk is done; until then the request and the data it points to stay alive
            // and unmoved, and both have the lengths given.
            let ok = unsafe {
                DeviceIoControl(
                    self.0.as_raw_handle(),
                    IOCTL_SCSI_PASS_THROUGH_DIRECT,
                    at,
                    size,
                    at,
                    size,
                    &mut returned,
                    std::ptr::null_mut(),
                )
            };
            let report = if ok == 0 {
                // The request isn't brought up to date then; the data still may be there.
                let error = std::io::Error::last_os_error().raw_os_error();
                Report {
                    way: error.map_or(u32::MAX, |e| e as u32),
                    ..Default::default()
                }
            } else {
                Report {
                    status: request.ScsiStatus,
                    left: len as i64 - i64::from(request.DataTransferLength),
                    ..Default::default()
                }
            };
            if block.reads() {
                block.data().copy_from_slice(data);
            }
            block.finished(report)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_usb_device_with_the_exact_ids_is_a_screen() {
        assert!(is_screen(r"USB\VID_0402&PID_3922\5&2C7E91F4&0&3"));
        assert!(is_screen(r"usb\vid_0402&pid_3922\USBLCD"));
        for other in [
            // An ordinary stick, and the chip in its flash programmer.
            r"USB\VID_0781&PID_5567\4C530001230101117392",
            r"USB\VID_0402&PID_2019\5&2C7E91F4&0&3",
            // One interface of a composite device, and disks.
            r"USB\VID_0402&PID_3922&MI_00\6&2C7E91F4&0&0000",
            r"USBSTOR\DISK&VEN_USB&PROD_VID_0402&PID_3922\1&0",
            r"SCSI\DISK&VEN_SAMSUNG&PROD_SSD_990\5&1&0&000000",
            "",
        ] {
            assert!(!is_screen(other), "{other}");
        }
    }

    #[test]
    fn exactly_one_usb_disk_hangs_on_a_screen() {
        let disk = r"USBSTOR\Disk&Ven_USBLCD&Prod_&Rev_1.00\5&1&0&3&0".to_string();
        let cd = r"USBSTOR\CdRom&Ven_USBLCD&Prod_&Rev_1.00\5&1&0&3&1".to_string();
        let hard_disk = r"SCSI\Disk&Ven_Samsung&Prod_SSD_990\5&1&0&000000".to_string();
        assert_eq!(the_disk(&[]).unwrap(), None);
        assert_eq!(the_disk(std::slice::from_ref(&disk)).unwrap(), Some(&disk));
        for others in [
            vec![cd.clone()],
            vec![hard_disk],
            vec![String::new()],
            vec![disk.clone(), disk.clone()],
            vec![disk, cd],
        ] {
            assert!(the_disk(&others).is_err(), "{others:?}");
        }
    }
}
