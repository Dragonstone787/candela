//! Finding and opening the connections of manufacturers' devices that aren't HID: raw USB
//! and serial ports.
//!
//! Only an interface of the maker's own class (0xFF) is claimed on raw USB, never one the
//! system has a driver for (a drive, a network adapter, a keyboard), and a serial port only
//! by the exact USB id of its device; ids that many boards share are refused when the
//! package is read (`manifest.rs`).

use candela_core::{DeviceError, DeviceResult};
use candela_drivers::hid_util::{self, HidIo};
use candela_drivers::serial_port::{self, UsbPort};
use candela_lcd::transport::BulkIo;
use candela_lcd::transport::usb::{self, InterfaceShape, NusbBulk};
use crate::manifest::{By, UsbMatch};
use crate::{Connection, Product};
use std::time::Duration;

/// The class of an interface that only its maker's software knows.
const OWN_CLASS: u8 = 0xFF;
/// How long a message may take to go out at most; a whole picture is the longest one.
const SENDS: Duration = Duration::from_millis(1500);
const HOLDERS: &str = "the manufacturer's own software may be open";

#[derive(Clone, Debug)]
enum Way {
    Bulk(Box<nusb::DeviceInfo>),
    Serial(UsbPort),
}

/// Where such a device is.
#[derive(Clone, Debug)]
pub struct Place {
    /// `usb:<vid>:<pid>:<bus>-<ports>`, or its serial port.
    pub path: String,
    pub ids: (u16, u16),
    pub serial: Option<String>,
    way: Way,
}

impl Place {
    fn by(&self) -> By {
        match self.way {
            Way::Bulk(_) => By::Bulk,
            Way::Serial(_) => By::Serial,
        }
    }

    /// Whether it is the one that `u` means. (Windows doesn't say which interface a serial
    /// port belongs to.)
    pub fn fits(&self, u: &UsbMatch) -> bool {
        let number = match &self.way {
            Way::Bulk(_) => None,
            Way::Serial(p) => p.interface.map(i32::from),
        };
        self.by() == u.by && self.ids == (u.vid, u.pid) && number.is_none_or(|n| u.interface.is_none_or(|w| w == n))
    }

    /// The device's stable id: by its serial number, or by its place without one and where
    /// all units have the same (`shared`).
    pub fn id(&self, driver: &str, shared: bool) -> String {
        let tail = self.serial.as_deref().filter(|_| !shared).unwrap_or(&self.path);
        hid_util::sanitize_id(&format!("{driver}:{:04x}:{:04x}:{tail}", self.ids.0, self.ids.1))
    }

    /// Opens it as `u` says.
    pub fn open(&self, u: &UsbMatch) -> Result<Box<dyn HidIo>, String> {
        match &self.way {
            Way::Bulk(info) => Endpoints::open(info, u).map(|e| Box::new(e) as _).map_err(|e| e.to_string()),
            Way::Serial(port) => serial_port::open_bytes(port, u.baud),
        }
    }
}

/// Where the devices are that `wanted` names. Nothing is opened, and only the lists
/// that are needed are read.
pub fn places<'a>(wanted: impl Iterator<Item = &'a UsbMatch>) -> Vec<Place> {
    let wanted: Vec<&UsbMatch> = wanted.filter(|u| u.by != By::Hid).collect();
    let mut out = Vec::new();
    let said = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let bulk: Vec<(u16, u16)> = wanted.iter().filter(|u| u.by == By::Bulk).map(|u| (u.vid, u.pid)).collect();
    if !bulk.is_empty() {
        match usb::list(&bulk) {
            Ok(list) => out.extend(list.into_iter().map(|d| Place {
                path: candela_lcd::drivers::usb_key(&d),
                ids: (d.vendor_id(), d.product_id()),
                serial: said(d.serial_number()),
                way: Way::Bulk(Box::new(d)),
            })),
            Err(e) => tracing::debug!("manufacturers' devices: {e}"),
        }
    }
    if wanted.iter().any(|u| u.by == By::Serial) {
        out.extend(serial_port::list().into_iter().map(|p| Place {
            path: p.path.clone(),
            ids: (p.vid, p.pid),
            serial: said(p.serial.as_deref()),
            way: Way::Serial(p),
        }));
    }
    out.retain(|p| wanted.iter().any(|u| p.fits(u)));
    out
}

/// The other connection of a device that is open by HID and has this serial number: the
/// only one there is, or the one with the same number.
pub fn beside(u: &UsbMatch, serial: Option<&str>) -> Result<Box<dyn HidIo>, String> {
    let there = places(std::iter::once(u));
    let same: Vec<&Place> = match there.len() {
        0 | 1 => there.iter().collect(),
        _ => there.iter().filter(|p| serial.is_some() && p.serial.as_deref() == serial).collect(),
    };
    match (same[..].first(), same.len()) {
        (Some(p), 1) => p.open(u),
        (None, _) if there.is_empty() => Err("its other USB connection isn't there".into()),
        _ => Err("two of these devices are connected, and without a serial number of its own nothing tells which connection belongs to which".into()),
    }
}

/// A device's serial number, if it has a real one.
pub fn serial(info: &hidapi::DeviceInfo) -> Option<String> {
    info.serial_number().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Opens a HID interface of `product`, and the device's other connection if its package
/// names one. `rescue`: only its fans matter, so it does without one that can't be opened.
pub fn connect(api: &hidapi::HidApi, info: &hidapi::DeviceInfo, product: &Product, rescue: bool) -> Result<Connection, String> {
    let ids = (info.vendor_id(), info.product_id());
    let other = product.every_usb().find(|u| u.by != By::Hid && (u.vid, u.pid) == ids);
    let raw = match other.map(|u| beside(u, serial(info).as_deref())).transpose() {
        Err(_) if rescue => None,
        raw => raw?,
    };
    let hid = hid_util::with_input_reports(hid_util::open_device(api, info)?, info);
    Ok(Connection::new(Some(Box::new(hid)), raw))
}

/// The two bulk endpoints of an interface.
struct Endpoints {
    io: NusbBulk,
    out: Option<u8>,
    inp: Option<u8>,
}

/// The endpoints of an interface that `u` means, if it is that one.
fn endpoints(shape: &InterfaceShape, u: &UsbMatch) -> Option<(Option<u8>, Option<u8>)> {
    let one = |named: Option<u8>, all: Vec<u8>| match named {
        Some(e) => shape.has(e).then_some(Some(e)),
        None => Some(all.first().copied()),
    };
    if shape.class != OWN_CLASS || u.interface.is_some_and(|n| n != i32::from(shape.number)) {
        return None;
    }
    let (out, inp) = (one(u.out, shape.outs())?, one(u.inp, shape.ins())?);
    (out.is_some() || inp.is_some()).then_some((out, inp))
}

impl Endpoints {
    fn open(info: &nusb::DeviceInfo, u: &UsbMatch) -> DeviceResult<Self> {
        let number = usb::find_interface(info, HOLDERS, |s| endpoints(s, u).is_some())?.ok_or_else(|| {
            DeviceError::Unsupported("it has no interface of its maker's own class (0xFF) with the bulk endpoints the package names".into())
        })?;
        let io = NusbBulk::open_unused(info.clone(), number, HOLDERS)?;
        let (out, inp) = endpoints(&io.shape()?, u).ok_or(DeviceError::Disconnected)?;
        Ok(Self { io, out, inp })
    }
}

impl Drop for Endpoints {
    /// (Closing it cuts off what is still on its way.)
    fn drop(&mut self) {
        if let Some(out) = self.out {
            let _ = self.io.finish(out, SENDS);
        }
    }
}

impl HidIo for Endpoints {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.write_within(data, SENDS)
    }

    fn write_within(&mut self, data: &[u8], limit: Duration) -> DeviceResult<usize> {
        let out = self.out.ok_or_else(|| DeviceError::Unsupported("the interface has no endpoint out".into()))?;
        self.io.send_whole(out, data, limit.min(SENDS)).map(|()| data.len())
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        let inp = self.inp.ok_or_else(|| DeviceError::Unsupported("the interface has no endpoint in".into()))?;
        self.io.read(inp, buf, Duration::from_millis(timeout_ms.max(1) as u64))
    }

    fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
        Err(DeviceError::Unsupported("reports on a bulk endpoint".into()))
    }

    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        Err(DeviceError::Unsupported("reports on a bulk endpoint".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn wants(change: Value) -> UsbMatch {
        let mut u = json!({ "vid": "1209", "pid": "0001", "by": "bulk" });
        change.as_object().unwrap().iter().for_each(|(k, v)| u[k] = v.clone());
        serde_json::from_value(u).unwrap()
    }

    #[test]
    fn only_a_makers_own_interface_is_claimed() {
        let shape = |number, class, ends: &[u8]| InterfaceShape { number, class, bulk: ends.iter().map(|e| (*e, 512)).collect() };
        let own = shape(1, 0xFF, &[0x01, 0x81, 0x02]);
        assert_eq!(endpoints(&own, &wants(json!({}))), Some((Some(1), Some(0x81))));
        assert_eq!(endpoints(&own, &wants(json!({ "interface": 1, "out": "02" }))), Some((Some(2), Some(0x81))));
        assert_eq!(endpoints(&own, &wants(json!({ "interface": 0 }))), None);
        assert_eq!(endpoints(&own, &wants(json!({ "in": "83" }))), None);
        assert_eq!(endpoints(&shape(0, 0xFF, &[0x01]), &wants(json!({}))), Some((Some(1), None)));
        assert_eq!(endpoints(&shape(0, 0xFF, &[]), &wants(json!({}))), None);
        // A USB stick, and a serial port.
        for class in [0x08, 0x0A] {
            assert_eq!(endpoints(&shape(0, class, &[0x01, 0x81]), &wants(json!({}))), None);
        }
    }

    #[test]
    fn a_serial_port_is_found_by_its_ids_and_interface() {
        let port = UsbPort { path: "/dev/ttyACM0".into(), vid: 0x1209, pid: 1, serial: Some(" A1 ".into()), interface: Some(2) };
        let place = Place { path: port.path.clone(), ids: (0x1209, 1), serial: Some("A1".into()), way: Way::Serial(port) };
        assert!(place.fits(&wants(json!({ "by": "serial" }))));
        assert!(place.fits(&wants(json!({ "by": "serial", "interface": 2 }))));
        assert!(!place.fits(&wants(json!({ "by": "serial", "interface": 0 }))));
        assert!(!place.fits(&wants(json!({}))) && !place.fits(&wants(json!({ "by": "serial", "pid": "0002" }))));
        assert_eq!(place.id("maker_example", false), "maker_example:1209:0001:A1");
        assert_eq!(place.id("maker_example", true), "maker_example:1209:0001:_dev_ttyACM0");
    }
}
