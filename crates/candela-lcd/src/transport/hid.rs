//! [`HidIo`] over the lighting drivers' HID transport
//! ([`candela_drivers::hid_util`]: hidapi's pure-Rust backends, hidraw on Linux and
//! the native HID API on Windows), plus stable names for HID devices.
//!
//! The screens and the lighting drivers share that one implementation, so what a
//! failed transfer means is decided in one place ([`hid_util::classify`]): an
//! unplugged device (ENODEV or ESHUTDOWN on Linux, `ERROR_DEVICE_NOT_CONNECTED`
//! 1167 and the like on Windows) is [`DeviceError::Disconnected`], which tells the
//! service to stop retrying, and a write that timed out is [`DeviceError::Timeout`]
//! and on Windows closes the handle ([`hid_util::HidHandle`]).

use super::HidIo;
use candela_core::{DeviceError, DeviceResult};
use candela_drivers::hid_lamparray::descriptor::{self, Kind};
use candela_drivers::hid_util::{self, HidIo as DriverHidIo};
use hidapi::HidApi;
use std::ffi::CStr;
use std::time::Duration;

/// Where a USB HID interface sits, from its Linux sysfs path, and the key of the
/// physical device behind an interface: the lighting drivers' own, so ids look
/// alike across drivers.
pub use candela_drivers::hid_util::{physical_key, usb_location_from_sysfs};

/// An open HID interface: a handle of the drivers' HID transport, the real one unless
/// a test hands in another (the drivers' `MockIo` or `ReplayIo`).
pub struct HidapiIo<I = hid_util::HidHandle> {
    dev: I,
}

impl<I: DriverHidIo> HidapiIo<I> {
    pub fn new(dev: I) -> Self {
        Self { dev }
    }
}

impl HidapiIo {
    /// Opens the interface described by `info`, with an error message that says what
    /// usually went wrong.
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, holder_hint: &str) -> DeviceResult<Self> {
        hid_util::open_device(api, info)
            .map(Self::new)
            .map_err(|e| open_error(e, holder_hint))
    }

    /// Opens the interface at `path` (a path from an earlier enumeration).
    pub fn open_path(path: &CStr, holder_hint: &str) -> DeviceResult<Self> {
        let api =
            candela_drivers::hid_util::search::list_all().map_err(|e| DeviceError::Io(format!("USB HID unavailable: {e}")))?;
        hid_util::open_path(&api, path)
            .map(Self::new)
            .map_err(|e| open_error(e, holder_hint))
    }
}

/// The interface `wanted` picks, looked for afresh, with the list it came from: its
/// old path may be another device's by now.
pub fn find_again(
    wanted: impl Fn(&hidapi::DeviceInfo) -> bool,
) -> DeviceResult<(HidApi, hidapi::DeviceInfo)> {
    let api = candela_drivers::hid_util::search::list_all().map_err(|e| DeviceError::Io(format!("USB HID unavailable: {e}")))?;
    let found = api.device_list().find(|d| wanted(d)).cloned();
    Ok((api, found.ok_or(DeviceError::Disconnected)?))
}

/// Opens the interface described by `info` if its reports are the described ones:
/// without report ids, `output` bytes out and, where given, `input` bytes in. Only its
/// report descriptor is read.
pub fn open_with_reports(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    holder_hint: &str,
    output: u32,
    input: Option<u32>,
) -> DeviceResult<HidapiIo> {
    let io = hid_util::open_device(api, info).map_err(|e| open_error(e, holder_hint))?;
    let mut desc = vec![0; 4096];
    let n = io
        .get_report_descriptor(&mut desc)
        .map_err(|e| DeviceError::Io(format!("reading its report descriptor failed: {e}")))?;
    check_reports(&desc[..n], output, input).map_err(DeviceError::Unsupported)?;
    Ok(HidapiIo::new(io))
}

/// Whether a report descriptor has the reports [`open_with_reports`] asks for.
pub fn check_reports(desc: &[u8], output: u32, input: Option<u32>) -> Result<(), String> {
    let (fields, ids) = descriptor::parse_with_ids(desc)?;
    let len = |kind| {
        let ends = fields.iter().filter(|f| f.kind == kind).map(|f| f.end());
        ends.max().unwrap_or(0).div_ceil(8)
    };
    let (out, inp) = (len(Kind::Output), len(Kind::Input));
    if !ids.is_empty() || out != output || input.is_some_and(|n| n != inp) {
        return Err(format!(
            "not the reports Candela knows for this screen: {out} bytes out, {inp} in, {} report ids",
            ids.len()
        ));
    }
    Ok(())
}

/// Adds which programs may hold the device to an open error. Linux messages say
/// that missing udev permissions are the usual cause instead.
pub(crate) fn open_error(message: String, holder_hint: &str) -> DeviceError {
    if cfg!(target_os = "linux") {
        DeviceError::Io(message)
    } else {
        DeviceError::Io(format!("{message} ({holder_hint})"))
    }
}

/// A read timeout as hidapi takes it: whole milliseconds, at least 1 (0 would not
/// wait at all) and at most `i32::MAX`.
fn timeout_ms(timeout: Duration) -> i32 {
    timeout.as_millis().clamp(1, i32::MAX as u128) as i32
}

impl<I: DriverHidIo> HidIo for HidapiIo<I> {
    fn write(&mut self, report: &[u8]) -> DeviceResult<()> {
        DriverHidIo::write(&mut self.dev, report).map(|_| ())
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        match DriverHidIo::read_timeout(&mut self.dev, buf, timeout_ms(timeout))? {
            0 => Err(DeviceError::Timeout),
            n => Ok(n),
        }
    }
}

/// A stable device id: `driver:vid:pid:serial`. Without a serial number, the USB
/// port on Linux (`usb-0000:00:14.0-4.2:1.1`, since `/dev/hidrawN` numbering
/// changes between boots) and the HID path elsewhere (on Windows it embeds a
/// port-based instance id). The lighting drivers' ids ([`hid_util::device_id`]).
pub fn stable_id(driver: &str, info: &hidapi::DeviceInfo) -> String {
    hid_util::device_id(driver, info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_drivers::hid_util::MockIo;
    use std::path::Path;

    #[test]
    fn usb_location_from_sysfs_paths() {
        let hub = Path::new(
            "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4.2/1-4.2:1.1/0003:0416:7391.0005",
        );
        assert_eq!(
            usb_location_from_sysfs(hub),
            Some(("0000:00:14.0-4.2".to_string(), ":1.1".to_string()))
        );
        let bt = Path::new(
            "/sys/devices/platform/AMDI0010:01/i2c-1/i2c-ELAN0001:00/0018:04F3:3195.0003",
        );
        assert_eq!(usb_location_from_sysfs(bt), None);
    }

    #[test]
    fn reports_go_through_the_drivers_transport() {
        let mock = MockIo::new();
        let mut io = HidapiIo::new(mock.clone());
        io.write(&[0x01, 0x81, 0, 0]).unwrap();
        assert_eq!(mock.writes(), vec![vec![0x01, 0x81, 0, 0]]);
        mock.push_reply(vec![0x01, 0x81, 7]);
        let mut buf = [0u8; 64];
        assert_eq!(io.read(&mut buf, Duration::from_millis(20)).unwrap(), 3);
        assert_eq!(&buf[..3], &[0x01, 0x81, 7]);
        // Nothing waiting, or an empty report: nothing arrived.
        assert!(matches!(
            io.read(&mut buf, Duration::from_millis(20)),
            Err(DeviceError::Timeout)
        ));
        mock.push_reply(Vec::new());
        assert!(matches!(
            io.read(&mut buf, Duration::from_millis(20)),
            Err(DeviceError::Timeout)
        ));
    }

    /// A handle whose transfers fail the way hidapi reports an unplugged device,
    /// run through the drivers' error mapping as their hidapi handle does.
    struct Unplugged;

    impl DriverHidIo for Unplugged {
        fn write(&mut self, _data: &[u8]) -> DeviceResult<usize> {
            Err(gone())
        }
        fn read_timeout(&mut self, _buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
            Err(gone())
        }
        fn send_feature_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
            Err(gone())
        }
        fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
            Err(gone())
        }
    }

    fn gone() -> DeviceError {
        let raw = if cfg!(windows) {
            "hid_write/GetOverlappedResult: (os error 1167)"
        } else {
            "No such device (os error 19)"
        };
        hid_util::classify(DeviceError::Io(raw.into()))
    }

    #[test]
    fn an_unplugged_screen_is_disconnected() {
        let mut io = HidapiIo::new(Unplugged);
        assert!(matches!(
            io.write(&[0xEC, 0xDC]),
            Err(DeviceError::Disconnected)
        ));
        let mut buf = [0u8; 8];
        assert!(matches!(
            io.read(&mut buf, Duration::from_millis(5)),
            Err(DeviceError::Disconnected)
        ));
    }

    #[test]
    fn reports_of_another_size_or_with_ids_are_refused() {
        // A vendor collection with 64 bytes in and 1024 out.
        let desc = |id: &[u8]| {
            let mut d = vec![0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01];
            d.extend(id);
            d.extend([0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08]);
            d.extend([0x95, 0x40, 0x09, 0x02, 0x81, 0x02]);
            d.extend([0x96, 0x00, 0x04, 0x09, 0x03, 0x91, 0x02, 0xC0]);
            d
        };
        assert_eq!(check_reports(&desc(&[]), 1024, Some(64)), Ok(()));
        assert_eq!(check_reports(&desc(&[]), 1024, None), Ok(()));
        assert!(check_reports(&desc(&[]), 1024, Some(16)).is_err());
        assert!(check_reports(&desc(&[]), 64, None).is_err());
        assert!(check_reports(&desc(&[0x85, 0x02]), 1024, None).is_err());
        assert!(check_reports(&[], 1024, None).is_err());
    }

    #[test]
    fn timeouts_are_whole_milliseconds() {
        assert_eq!(timeout_ms(Duration::ZERO), 1);
        assert_eq!(timeout_ms(Duration::from_micros(1500)), 1);
        assert_eq!(timeout_ms(Duration::from_millis(100)), 100);
        assert_eq!(timeout_ms(Duration::MAX), i32::MAX);
    }
}
