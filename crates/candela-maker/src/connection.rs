//! The ways to one device: its HID interface, and one of its own that isn't HID (raw USB,
//! or a serial port). A device may have both, such as a cooler whose screen takes its
//! pictures on an endpoint of its own.
//!
//! Which way a message goes, its kind says ([`Report`]): reports go to the HID interface,
//! `data` goes the other way.

use crate::messages::Report;
use crate::practice::Practice;
use candela_core::{DeviceError, DeviceResult};
use candela_drivers::hid_util::HidIo;
use std::time::Duration;

/// How long a message that makes a fan safe may take: longer than the one before it may
/// still need ([`crate::messages::MAX_SLOW`]).
const RESCUE: Duration = Duration::from_secs(6);

/// The open ways to a device.
#[derive(Default)]
pub struct Connection {
    hid: Option<Box<dyn HidIo>>,
    /// Bytes as they are: [`HidIo::write`] sends them, [`HidIo::read_timeout`] reads what
    /// arrived.
    raw: Option<Box<dyn HidIo>>,
    /// An error left open how much of the last data the device got. It counts bytes to know
    /// where a message ends, so nobody knows what it would make of the next one.
    unsure: bool,
}

impl From<Box<dyn HidIo>> for Connection {
    fn from(hid: Box<dyn HidIo>) -> Self {
        Self::new(Some(hid), None)
    }
}

/// A practice device takes everything, whichever way it comes, and answers the same way.
impl From<Practice> for Connection {
    fn from(p: Practice) -> Self {
        Self::new(Some(Box::new(p.clone())), Some(Box::new(p)))
    }
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Connection(hid: {}, raw: {})", self.hid.is_some(), self.raw.is_some())
    }
}

fn missing(what: &str) -> DeviceError {
    DeviceError::Unsupported(format!("the package names no {what} for this device"))
}

impl Connection {
    pub fn new(hid: Option<Box<dyn HidIo>>, raw: Option<Box<dyn HidIo>>) -> Self {
        Self { hid, raw, unsure: false }
    }

    /// The same with something around each of its ways.
    pub fn around(self, f: impl Fn(Box<dyn HidIo>) -> Box<dyn HidIo>) -> Self {
        Self { hid: self.hid.map(&f), raw: self.raw.map(&f), unsure: self.unsure }
    }

    fn hid(&mut self) -> DeviceResult<&mut dyn HidIo> {
        self.hid.as_deref_mut().map(|io| io as &mut dyn HidIo).ok_or_else(|| missing("HID interface"))
    }

    fn raw(&mut self) -> DeviceResult<&mut dyn HidIo> {
        self.raw.as_deref_mut().map(|io| io as &mut dyn HidIo).ok_or_else(|| missing("bulk or serial connection"))
    }

    /// Sends one message whole. `limit`: how long data may take. One that takes longer is a
    /// timeout, but it still goes out whole, before the next one. After any other error with
    /// data nothing more is sent: the device has to be opened again.
    pub fn send(&mut self, report: Report, data: &[u8], limit: Duration) -> DeviceResult<()> {
        match report {
            Report::Output => self.hid()?.write(data).map(|_| ()),
            Report::Feature => self.hid()?.send_feature_report(data),
            Report::OutputControl => self.hid()?.send_output_report(data),
            Report::Data if self.unsure => Err(DeviceError::Disconnected),
            Report::Data => {
                let sent = match self.raw()?.write_within(data, limit) {
                    Ok(n) if n < data.len() => Err(DeviceError::Io(format!("only {n} of {} bytes went out", data.len()))),
                    sent => sent.map(|_| ()),
                };
                self.unsure = sent.as_ref().is_err_and(|e| !matches!(e, DeviceError::Timeout));
                sent
            }
        }
    }

    /// For the messages that make a fan safe: trying is better than not, whatever went wrong
    /// before. Everything else stays shut out as it was.
    pub fn send_anyway(&mut self, report: Report, data: &[u8]) -> DeviceResult<()> {
        let unsure = std::mem::take(&mut self.unsure);
        let sent = self.send(report, data, RESCUE);
        self.unsure |= unsure;
        sent
    }

    /// Reads into `data`, as a module asks for it: `how` 0 waits for an input report, 1
    /// reads the feature report and 2 asks for the input report whose id is the first
    /// byte, 3 waits for data. `None` for any other number.
    pub fn receive(&mut self, how: i32, data: &mut [u8], wait: Duration) -> Option<DeviceResult<usize>> {
        let ms = wait.as_millis() as i32;
        Some(match how {
            0 => self.hid().and_then(|io| io.read_timeout(data, ms)),
            1 => self.hid().and_then(|io| io.get_feature_report(data)),
            2 => self.hid().and_then(|io| io.get_input_report_within(data, wait)),
            3 => self.raw().and_then(|io| io.read_timeout(data, ms)),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn each_kind_of_message_goes_its_own_way() {
        let (hid, raw) = (Practice::default(), Practice::default());
        let (on_hid, on_raw) = (hid.got.clone(), raw.got.clone());
        let mut c = Connection::new(Some(Box::new(hid)), Some(Box::new(raw)));
        for r in [Report::Output, Report::Feature] {
            c.send(r, &[1], SECOND).unwrap();
        }
        c.send(Report::Data, &[2; 5000], SECOND).unwrap();
        assert_eq!((on_hid.lock().unwrap().len(), on_raw.lock().unwrap().len()), (2, 1));
        let mut only = Connection::new(None, Some(Box::new(Practice::default())));
        assert!(matches!(only.send(Report::Output, &[1], SECOND), Err(DeviceError::Unsupported(_))));
        assert!(matches!(only.receive(3, &mut [0; 4], Duration::ZERO), Some(Err(DeviceError::Timeout))));
        assert!(only.receive(4, &mut [0; 4], Duration::ZERO).is_none());
    }

    #[test]
    fn after_a_cut_no_data_goes_out_until_the_device_is_opened_again() {
        /// Fails as it is told, once each.
        struct Fails(Vec<DeviceResult<usize>>);
        impl HidIo for Fails {
            fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
                self.0.pop().unwrap_or(Ok(data.len()))
            }
            fn read_timeout(&mut self, _: &mut [u8], _: i32) -> DeviceResult<usize> {
                Err(DeviceError::Timeout)
            }
            fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
                Ok(())
            }
            fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
                Err(DeviceError::Timeout)
            }
        }
        for wrong in [Err(DeviceError::Io("it stalled".into())), Ok(3)] {
            let mut c = Connection::new(None, Some(Box::new(Fails(vec![wrong, Err(DeviceError::Timeout)]))));
            assert!(matches!(c.send(Report::Data, &[1; 9], SECOND), Err(DeviceError::Timeout)));
            assert!(matches!(c.send(Report::Data, &[1; 9], SECOND), Err(DeviceError::Io(_))), "a late one is no reason to stop");
            assert!(matches!(c.send(Report::Data, &[1; 9], SECOND), Err(DeviceError::Disconnected)));
            c.send_anyway(Report::Data, &[1; 9]).unwrap();
            assert!(matches!(c.send(Report::Data, &[1; 9], SECOND), Err(DeviceError::Disconnected)), "only the rescue may");
        }
    }
}
