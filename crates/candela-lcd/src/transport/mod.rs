//! The two ways LCD drivers talk to hardware, each behind a small trait so every
//! packet sequence can be tested against [`mock::MockBus`]:
//!
//! - [`HidIo`]: HID output/input reports. Its one hardware implementation,
//!   [`hid::HidapiIo`], is the lighting drivers' HID transport
//!   (`candela_drivers::hid_util`), so screens and lighting recognise an unplugged
//!   device or a stuck write the same way.
//! - [`BulkIo`]: raw USB bulk or interrupt endpoints, implemented with `nusb`
//!   ([`usb::NusbBulk`]); on Windows this needs the WinUSB driver on the interface.
//!
//! Every read takes a timeout and reports [`DeviceError::Timeout`] when nothing
//! arrived. HID writes are bounded by the OS (about 5 s on Linux, 1 s on Windows);
//! bulk writes take an explicit timeout.
//!
//! [`replay`] plays a recorded HID trace as the device's side of a [`mock::MockBus`].

pub mod hid;
pub mod mock;
pub mod replay;
pub mod usb;

use candela_core::{DeviceError, DeviceResult};
use std::time::Duration;

/// HID report I/O. Buffers follow hidapi conventions: byte 0 of every write and
/// read is the report id.
pub trait HidIo: Send {
    /// Sends one output report.
    fn write(&mut self, report: &[u8]) -> DeviceResult<()>;
    /// Reads one input report into `buf`, waiting at most `timeout`. Returns
    /// [`DeviceError::Timeout`] if nothing arrived.
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize>;
}

/// USB bulk (or interrupt) endpoint I/O on one claimed interface.
pub trait BulkIo: Send {
    /// Sends `data` as one transfer on the OUT endpoint `endpoint`. Returns the number
    /// of bytes the device accepted; a short count means the transfer was cut off.
    fn write(&mut self, endpoint: u8, data: &[u8], timeout: Duration) -> DeviceResult<usize>;
    /// Reads one transfer from the IN endpoint `endpoint` into `buf`. Returns
    /// [`DeviceError::Timeout`] if nothing arrived.
    fn read(&mut self, endpoint: u8, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize>;
    /// Sends `data` on `out` and reads one transfer from `inp` into `buf`, with the
    /// read already waiting before the write where the transport can do that; both
    /// wait at most `timeout`. A write cut off is an error.
    fn exchange(
        &mut self,
        out: u8,
        data: &[u8],
        inp: u8,
        buf: &mut [u8],
        timeout: Duration,
    ) -> DeviceResult<usize> {
        if self.write(out, data, timeout)? != data.len() {
            return Err(DeviceError::Io("the write was cut off".into()));
        }
        self.read(inp, buf, timeout)
    }
    /// Clears a halt (stall) on an endpoint.
    fn clear_halt(&mut self, endpoint: u8) -> DeviceResult<()>;
    /// Closes the USB handle and opens it again (no port reset), then clears both
    /// endpoint halts. Vendor tools call this "ReInitDev".
    fn reopen(&mut self) -> DeviceResult<()> {
        Err(DeviceError::Unsupported("reopen".into()))
    }
}

impl<T: HidIo + ?Sized> HidIo for Box<T> {
    fn write(&mut self, report: &[u8]) -> DeviceResult<()> {
        (**self).write(report)
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        (**self).read(buf, timeout)
    }
}

impl<T: BulkIo + ?Sized> BulkIo for Box<T> {
    fn write(&mut self, endpoint: u8, data: &[u8], timeout: Duration) -> DeviceResult<usize> {
        (**self).write(endpoint, data, timeout)
    }

    fn read(&mut self, endpoint: u8, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        (**self).read(endpoint, buf, timeout)
    }

    fn exchange(
        &mut self,
        out: u8,
        data: &[u8],
        inp: u8,
        buf: &mut [u8],
        timeout: Duration,
    ) -> DeviceResult<usize> {
        (**self).exchange(out, data, inp, buf, timeout)
    }

    fn clear_halt(&mut self, endpoint: u8) -> DeviceResult<()> {
        (**self).clear_halt(endpoint)
    }

    fn reopen(&mut self) -> DeviceResult<()> {
        (**self).reopen()
    }
}

/// A stable id fragment for a USB device: its serial number, or the bus and port
/// path when there is none. Characters awkward in URLs are replaced.
pub fn stable_tail(serial: Option<&str>, location: &str) -> String {
    let raw = match serial.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.to_string(),
        None => location.to_string(),
    };
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_tail_prefers_serial_and_sanitises() {
        assert_eq!(stable_tail(Some(" AB12 "), "1-3.2"), "AB12");
        assert_eq!(stable_tail(None, "usb 1-3.2"), "usb_1-3.2");
        assert_eq!(stable_tail(Some(""), "/dev/hidraw3"), "_dev_hidraw3");
    }
}
