//! Windows' calls for `usb_reset.rs`: the device tree (cfgmgr32) and the USB hub's
//! requests. Everything here acts on the one device or port it is told; which one, the
//! rules in `usb_reset.rs` decide.

use super::{OnPort, Place, ResetError, Usb, Way};
use candela_drivers::hid_util::usb_place_of_path;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_ListW, CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CM_Query_And_Remove_SubTreeW,
    CM_REMOVE_UI_NOT_OK, CM_SETUP_DEVNODE_READY, CM_Setup_DevNode, CR_SUCCESS, MAX_DEVICE_ID_LEN,
};
use windows_sys::Win32::Devices::Properties::{
    DEVPKEY_Device_Address, DEVPKEY_Device_Driver, DEVPKEY_Device_LastArrivalDate, DEVPROP_TYPE_FILETIME, DEVPROP_TYPE_STRING,
    DEVPROP_TYPE_UINT32, DEVPROPTYPE,
};
use windows_sys::Win32::Devices::Usb::{
    GUID_DEVINTERFACE_USB_HUB, IOCTL_USB_GET_NODE_CONNECTION_DRIVERKEY_NAME, IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX,
    IOCTL_USB_HUB_CYCLE_PORT,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, DEVPROPKEY, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows_sys::Win32::System::IO::DeviceIoControl;

/// This PC's USB devices.
pub struct Windows;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn text(chars: &[u16]) -> String {
    let len = chars.iter().position(|&c| c == 0).unwrap_or(chars.len());
    String::from_utf16_lossy(&chars[..len])
}

/// The node of a device that is there now.
fn node(instance: &str) -> Result<u32, String> {
    let id = wide(instance);
    let mut node = 0;
    // SAFETY: `id` is NUL-ended; `node` is a local.
    match unsafe { CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } {
        CR_SUCCESS => Ok(node),
        cr => Err(format!("Windows doesn't find it (configuration manager error {cr})")),
    }
}

/// A node's property of type `kind`, at most `N` bytes.
fn property<const N: usize>(node: u32, key: &DEVPROPKEY, kind: DEVPROPTYPE) -> Option<Vec<u8>> {
    let mut buf = [0u8; N];
    let mut size = N as u32;
    let mut got: DEVPROPTYPE = 0;
    // SAFETY: `buf` holds `size` bytes; the other pointers are locals.
    let cr = unsafe { CM_Get_DevNode_PropertyW(node, key, &mut got, buf.as_mut_ptr(), &mut size, 0) };
    (cr == CR_SUCCESS && got == kind && size as usize <= N).then(|| buf[..size as usize].to_vec())
}

/// When the device last arrived (a FILETIME as one number).
pub fn arrived(instance: &str) -> Option<u64> {
    let v = property::<8>(node(instance).ok()?, &DEVPKEY_Device_LastArrivalDate, DEVPROP_TYPE_FILETIME)?;
    Some(u64::from_le_bytes(v.try_into().ok()?))
}

/// An open hub, closed when dropped.
struct Hub(HANDLE);

impl Drop for Hub {
    fn drop(&mut self) {
        // SAFETY: opened by `Hub::open`, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

impl Hub {
    /// Opens the hub with instance id `hub` through its one hub interface.
    fn open(hub: &str) -> Result<Self, String> {
        let id = wide(hub);
        let mut len = 0u32;
        // SAFETY: `id` is NUL-ended; `len` is a local.
        let cr = unsafe {
            CM_Get_Device_Interface_List_SizeW(&mut len, &GUID_DEVINTERFACE_USB_HUB, id.as_ptr(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
        };
        if cr != CR_SUCCESS || !(2..=4096).contains(&len) {
            return Err(format!("no hub interface (configuration manager error {cr})"));
        }
        let mut list = vec![0u16; len as usize];
        // SAFETY: `list` holds `len` characters.
        let cr = unsafe {
            CM_Get_Device_Interface_ListW(
                &GUID_DEVINTERFACE_USB_HUB,
                id.as_ptr(),
                list.as_mut_ptr(),
                len,
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            )
        };
        if cr != CR_SUCCESS {
            return Err(format!("no hub interface (configuration manager error {cr})"));
        }
        let paths: Vec<&[u16]> = list.split(|&c| c == 0).filter(|s| !s.is_empty()).collect();
        let [path] = paths[..] else {
            return Err(format!("{} hub interfaces", paths.len()));
        };
        let path: Vec<u16> = path.iter().copied().chain(std::iter::once(0)).collect();
        // SAFETY: `path` is NUL-ended; the handle is closed by `Hub`.
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            // SAFETY: a plain query.
            return Err(format!("the hub can't be opened (Windows error {})", unsafe { GetLastError() }));
        }
        Ok(Self(handle))
    }

    /// Sends a request that takes and gives back `buf`; returns how much came back.
    fn ask(&self, code: u32, buf: &mut [u8]) -> Result<usize, String> {
        let mut got = 0u32;
        let len = buf.len() as u32;
        let p = buf.as_mut_ptr();
        // SAFETY: `buf` holds `len` bytes and is used for both ways, as the hub driver
        // expects; the handle is synchronous, so the call is over when it returns.
        let ok = unsafe { DeviceIoControl(self.0, code, p.cast(), len, p.cast(), len, &mut got, std::ptr::null_mut()) };
        if ok == 0 {
            // SAFETY: a plain query.
            return Err(format!("Windows error {}", unsafe { GetLastError() }));
        }
        Ok((got as usize).min(buf.len()))
    }
}

impl Usb for Windows {
    fn instance_of(&self, path: &str) -> Option<String> {
        usb_place_of_path(path).map(|p| p.device)
    }

    fn present(&self, instance: &str) -> bool {
        node(instance).is_ok()
    }

    fn place(&self, instance: &str) -> Result<Place, String> {
        let node = node(instance)?;
        let port = property::<4>(node, &DEVPKEY_Device_Address, DEVPROP_TYPE_UINT32)
            .and_then(|v| v.try_into().ok())
            .map(u32::from_le_bytes)
            .filter(|p| (1..=255).contains(p))
            .ok_or("Windows doesn't say which port it is on")?;
        let key = property::<512>(node, &DEVPKEY_Device_Driver, DEVPROP_TYPE_STRING)
            .ok_or("Windows doesn't say its driver key")?;
        let key: Vec<u16> = key.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        let mut parent = 0;
        // SAFETY: `parent` is a local.
        let cr = unsafe { CM_Get_Parent(&mut parent, node, 0) };
        if cr != CR_SUCCESS {
            return Err(format!("Windows doesn't say its hub (configuration manager error {cr})"));
        }
        let mut id = [0u16; MAX_DEVICE_ID_LEN as usize + 1];
        // SAFETY: `id` holds as many characters as it says.
        let cr = unsafe { CM_Get_Device_IDW(parent, id.as_mut_ptr(), id.len() as u32, 0) };
        if cr != CR_SUCCESS {
            return Err(format!("Windows doesn't name its hub (configuration manager error {cr})"));
        }
        Ok(Place { hub: text(&id), port, driver_key: text(&key) })
    }

    fn on_port(&self, hub: &str, port: u32) -> Result<OnPort, String> {
        let hub = Hub::open(hub)?;
        // Room for the port's 30 longest possible pipes (11 bytes each) after the 35 bytes.
        let mut info = [0u8; super::INFO_LEN + 30 * 11];
        info[..4].copy_from_slice(&port.to_le_bytes());
        let n = hub.ask(IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX, &mut info)?;
        let mut key = [0u8; 8 + 512];
        key[..4].copy_from_slice(&port.to_le_bytes());
        let k = hub.ask(IOCTL_USB_GET_NODE_CONNECTION_DRIVERKEY_NAME, &mut key)?;
        super::parse_port(port, &info[..n], if k > 8 { &key } else { &[] }).ok_or_else(|| "its answer isn't understood".into())
    }

    fn cycle(&self, hub: &str, port: u32) -> Result<(), String> {
        let hub = Hub::open(hub)?;
        // USB_CYCLE_PORT_PARAMS: the port, then the status that comes back.
        let mut params = [0u8; 8];
        params[..4].copy_from_slice(&port.to_le_bytes());
        hub.ask(IOCTL_USB_HUB_CYCLE_PORT, &mut params)?;
        match u32::from_le_bytes([params[4], params[5], params[6], params[7]]) {
            0 => Ok(()),
            s => Err(format!("USB status {s:#010x}")),
        }
    }

    fn restart(&self, instance: &str) -> Result<(), String> {
        let node = node(instance)?;
        // Without CM_REMOVE_NO_RESTART, so anything that looks at the bus brings it
        // back should the set-up below fail. No window when a program objects.
        // SAFETY: no veto details are asked for.
        let cr = unsafe { CM_Query_And_Remove_SubTreeW(node, std::ptr::null_mut(), std::ptr::null_mut(), 0, CM_REMOVE_UI_NOT_OK) };
        if cr != CR_SUCCESS {
            return Err(format!("Windows didn't let go of it (configuration manager error {cr})"));
        }
        let mut cr = CR_SUCCESS;
        for _ in 0..5 {
            // SAFETY: a plain call with a node of this PC.
            cr = unsafe { CM_Setup_DevNode(node, CM_SETUP_DEVNODE_READY) };
            if cr == CR_SUCCESS {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        Err(format!("Windows didn't start it again (configuration manager error {cr}); plug it in again"))
    }
}

/// Runs `candela.exe --usb-reset INSTANCE [device]` with administrator rights (Windows
/// asks first) and waits for it.
pub fn elevate(instance: &str, way: Way) -> Result<Way, ResetError> {
    use crate::winctl::{Elevated, run_elevated};
    // Only letters, digits and a few signs: safe between quotes.
    if super::unit_ids(instance).is_none() {
        return Err(ResetError::Doubt("it isn't a device whose USB connection Candela resets".into()));
    }
    let exe = std::env::current_exe().map_err(|e| ResetError::Failed(e.to_string()))?;
    let how = if way == Way::Device { " device" } else { "" };
    match run_elevated(&exe, &format!("{} \"{instance}\"{how}", super::HELPER_ARG)) {
        Ok(code) => super::helper_result(code as i32),
        Err(Elevated::Declined) => Err(ResetError::Declined),
        Err(Elevated::Failed(e)) => Err(ResetError::Failed(e)),
    }
}
