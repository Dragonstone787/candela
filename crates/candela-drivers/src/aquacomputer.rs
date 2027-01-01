//! Aqua Computer's pumps, fan controllers, flow meters and other USB devices: the
//! values they measure. Readings only, mainly for Windows.
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! description in
//! [`docs/protocols/aquacomputer.md`](../../../docs/protocols/aquacomputer.md) and
//! Candela's own code alone; section numbers in comments are that description's.
//!
//! The protocol in short: most devices send input report 01 with everything they
//! measure once a second, unasked, so Candela only listens. Three old ones are asked
//! for a feature report once a second instead.
//!
//! The quirks:
//!
//! - **Nothing can be written.** Every setting, a fan's speed included, is part of one
//!   block that the device stores (section 6.2). The driver only holds the reading
//!   half of the device ([`Ear`]), which has no way to send anything.
//! - On Linux the kernel's driver gives the same values as hwmon sensors, which
//!   Candela reads already. Where it has the device ([`kernel_has`]), Candela leaves
//!   it alone, so nothing is shown twice.
//! - Some devices have a keyboard interface or several others: the one whose report
//!   01 has the right length is taken.
//! - 7FFF means that no sensor is there. The pressures, the water's quality and
//!   conductivity and a Leakshield's reservoir aren't shown: their units aren't known.
//! - aquasuite can run at the same time: each program gets its own copy of the
//!   reports.

use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo};
use crate::laptop_usb::report_len;
use crate::read_only::{ReadOnly, Source, describe, report_descriptor, sensor};
use crate::{Opened, SupportedDevice};
use candela_core::{Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult};
use candela_core::{SensorKind, SensorReading};
use hidapi::HidApi;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "aquacomputer";
const VENDOR: &str = "Aqua Computer";
const VID: u16 = 0x0C70;

/// The status report's id.
const STATUS: u8 = 1;
/// How long the first report may take (section 7), and how old the newest may be: one
/// comes each second and is looked for each second, so one that is 2 s old
/// (section 8) can still be the last but one.
const FIRST: Duration = Duration::from_secs(3);
/// Reports read in one go, at most.
const WAITING: usize = 64;
/// "No sensor".
const NONE: u16 = 0x7FFF;

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        // Not known (question 4); `open` looks for the one with the right report.
        interface: None,
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Every device of section 2.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0xF00E, "D5 Next"),
    entry(0xF011, "Octo"),
    entry(0xF00D, "Quadro"),
    entry(0xF00A, "Farbwerk"),
    entry(0xF010, "Farbwerk 360"),
    entry(0xF012, "High Flow Next"),
    entry(0xF014, "Leakshield"),
    entry(0xF015, "Ampinel"),
    entry(0xF00B, "Aquastream Ultimate"),
    entry(0xF001, "Aquaero"),
    entry(0xF003, "High Flow USB"),
    entry(0xF0B6, "Aquastream XT"),
    entry(0xF0BD, "Poweradjust 3"),
];

/// A value: where it is, and what it is divided by.
#[derive(Clone, Debug, PartialEq)]
struct Field {
    at: usize,
    key: String,
    label: String,
    kind: SensorKind,
    per: f64,
}

/// How a device's report is laid out (section 4).
#[derive(Clone, Debug)]
struct Layout {
    /// Asked for with this feature report id; `None`: it sends [`STATUS`] by itself.
    feature: Option<u8>,
    /// The report's length with its id, where the description gives it.
    len: Option<usize>,
    /// Where the serial number and the firmware version are.
    serial: Option<usize>,
    firmware: Option<usize>,
    fields: Vec<Field>,
}

impl Layout {
    fn status(len: Option<usize>) -> Self {
        Self {
            feature: None,
            len,
            serial: Some(0x03),
            firmware: Some(0x0D),
            fields: Vec::new(),
        }
    }

    fn feature(id: u8, len: usize) -> Self {
        Self {
            feature: Some(id),
            len: Some(len),
            serial: None,
            firmware: None,
            fields: Vec::new(),
        }
    }

    fn with(
        mut self,
        at: usize,
        key: impl Into<String>,
        label: impl Into<String>,
        kind: SensorKind,
        per: f64,
    ) -> Self {
        self.fields.push(Field {
            at,
            key: key.into(),
            label: label.into(),
            kind,
            per,
        });
        self
    }

    /// One temperature, in hundredths.
    fn temp(self, at: usize, key: &str, label: &str) -> Self {
        self.with(at, key, label, SensorKind::Temperature, 100.0)
    }

    /// `count` temperatures in a row.
    fn temps(mut self, at: usize, count: usize, key: &str, label: &str) -> Self {
        for i in 0..count {
            let n = i + 1;
            self = self.temp(at + 2 * i, &format!("{key}{n}"), &format!("{label} {n}"));
        }
        self
    }

    /// Tenths of a litre an hour.
    fn flow(self, at: usize, key: &str, label: &str) -> Self {
        self.with(at, key, label, SensorKind::Other, 10.0)
    }

    /// The five values of a fan or pump, in the order of the common block.
    fn turning(self, key: &str, label: &str, at: [Option<usize>; 5]) -> Self {
        let parts = [
            ("duty", " duty", SensorKind::Load, 100.0),
            ("voltage", " voltage", SensorKind::Voltage, 100.0),
            ("current", " current", SensorKind::Current, 1000.0),
            ("power", " power", SensorKind::Power, 100.0),
            ("speed", "", SensorKind::Fan, 1.0),
        ];
        let mut out = self;
        for (at, (part, text, kind, per)) in at.into_iter().zip(parts) {
            if let Some(at) = at {
                out = out.with(
                    at,
                    format!("{key}_{part}"),
                    format!("{label}{text}"),
                    kind,
                    per,
                );
            }
        }
        out
    }

    fn block(self, at: usize, key: &str, label: &str) -> Self {
        let parts = [0, 2, 4, 6, 8].map(|o| Some(at + o));
        self.turning(key, label, parts)
    }

    fn fans(mut self, at: &[usize]) -> Self {
        for (i, &at) in at.iter().enumerate() {
            self = self.block(at, &format!("fan{}", i + 1), &format!("Fan {}", i + 1));
        }
        self
    }

    /// The bytes a report must have at least.
    fn needs(&self) -> usize {
        let last = self.fields.iter().map(|f| f.at + 2);
        let serial = self.serial.map(|at| at + 4);
        last.chain(serial)
            .chain(self.firmware.map(|at| at + 2))
            .max()
            .unwrap_or(1)
    }

    /// The number at `at`: the old devices send the low byte first.
    fn number(&self, r: &[u8], at: usize) -> u16 {
        let b = [r[at], r[at + 1]];
        if self.feature.is_some() {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        }
    }

    /// Whether `r` is the device's report.
    fn fits(&self, r: &[u8]) -> bool {
        r.first() == Some(&self.feature.unwrap_or(STATUS))
            && r.len() >= self.needs().max(self.len.unwrap_or(0))
    }

    fn values(&self, r: &[u8], info: &DeviceInfo) -> Vec<SensorReading> {
        self.fields
            .iter()
            .filter_map(|f| {
                let raw = self.number(r, f.at);
                // Temperatures can be below zero.
                let v = if f.kind == SensorKind::Temperature {
                    f64::from(raw as i16)
                } else {
                    f64::from(raw)
                };
                let s = sensor(info, &f.key, f.kind, f.label.as_str(), v / f.per);
                (raw != NONE).then(|| match f.kind {
                    SensorKind::Other => s.with_unit("l/h"),
                    _ => s,
                })
            })
            .collect()
    }
}

/// The layout of a product (section 4).
fn layout(pid: u16) -> Option<Layout> {
    use SensorKind::{Current, Power, Temperature, Voltage};
    let made = "Software sensor";
    Some(match pid {
        0xF00E => Layout::status(Some(0x9E))
            .temp(0x57, "coolant", "Coolant")
            .temps(0x3F, 8, "software", made)
            .block(0x6C, "pump", "Pump")
            .block(0x5F, "fan", "Fan")
            .with(0x39, "5v_voltage", "5 V voltage", Voltage, 100.0)
            .with(0x37, "12v_voltage", "12 V voltage", Voltage, 100.0),
        0xF011 => Layout::status(Some(0x147))
            .temps(0x3D, 4, "temperature", "Sensor")
            .temps(0x45, 16, "software", made)
            .fans(&[0x7D, 0x8A, 0x97, 0xA4, 0xB1, 0xBE, 0xCB, 0xD8])
            .flow(0x7B, "flow", "Flow"),
        0xF00D => Layout::status(Some(0xDC))
            .temps(0x34, 4, "temperature", "Sensor")
            .temps(0x3C, 16, "software", made)
            .fans(&[0x70, 0x7D, 0x8A, 0x97])
            .flow(0x6E, "flow", "Flow"),
        0xF00A => Layout::status(Some(0xB6)).temps(0x2F, 4, "temperature", "Sensor"),
        0xF010 => Layout::status(Some(0xB6))
            .temps(0x32, 4, "temperature", "Sensor")
            .temps(0x3A, 16, "software", made),
        0xF012 => Layout::status(None)
            .temps(0x55, 2, "temperature", "Sensor")
            .flow(0x51, "flow", "Flow")
            .with(0x5B, "dissipated", "Dissipated power", Power, 1.0)
            .with(0x61, "5v_voltage", "5 V voltage", Voltage, 100.0)
            .with(0x63, "usb_voltage", "USB voltage", Voltage, 100.0),
        0xF014 => Layout::status(None)
            .temp(0x109, "temperature1", "Sensor 1")
            .temp(0x11F, "temperature2", "Sensor 2"),
        0xF015 => {
            let mut l = Layout::status(Some(0x220))
                .with(0xC7, "power", "Power", Power, 10.0)
                .with(0xC9, "current", "Current", Current, 100.0)
                .with(0xCF, "voltage", "Voltage", Voltage, 1000.0)
                .with(0xE1, "hot_spot", "Hot spot", Temperature, 100.0);
            for i in 0..6 {
                let (key, label) = (format!("wire{}", i + 1), format!("Wire {} current", i + 1));
                l = l.with(0x6F + 2 * i, key, label, Current, 1000.0);
            }
            l
        }
        0xF00B => Layout::status(None)
            .temps(0x2D, 2, "temperature", "Sensor")
            .turning(
                "pump",
                "Pump",
                [None, Some(0x3D), Some(0x53), Some(0x55), Some(0x51)],
            )
            .turning(
                "fan",
                "Fan",
                [None, Some(0x43), Some(0x41), Some(0x45), Some(0x47)],
            )
            .flow(0x37, "flow", "Flow"),
        0xF001 => {
            let mut l = Layout::status(None)
                .temps(0x65, 8, "temperature", "Sensor")
                .temps(0x85, 8, "software", made)
                .temps(0x95, 4, "calculated", "Calculated sensor")
                .flow(0xF9, "flow1", "Flow 1")
                .flow(0xFB, "flow2", "Flow 2");
            for (i, at) in [0x167, 0x173, 0x17F, 0x18B].into_iter().enumerate() {
                l = l.turning(
                    &format!("fan{}", i + 1),
                    &format!("Fan {}", i + 1),
                    [None, Some(at + 4), Some(at + 6), Some(at + 8), Some(at)],
                );
            }
            (l.serial, l.firmware) = (Some(0x07), Some(0x0B));
            l
        }
        0xF003 => {
            let mut l = Layout::feature(2, 0x76)
                .temps(0x2B, 2, "temperature", "Sensor")
                .flow(0x23, "flow", "Flow");
            (l.serial, l.firmware) = (Some(0x09), Some(0x03));
            l
        }
        0xF0B6 => {
            let mut l = Layout::feature(4, 0x42).temps(0x0D, 3, "temperature", "Sensor");
            (l.serial, l.firmware) = (Some(0x3A), Some(0x32));
            l
        }
        0xF0BD => Layout::feature(3, 0x32).temp(0x03, "temperature", "Temperature"),
        _ => return None,
    })
}

/// The reading half of a device: what the driver holds, so it can't send anything.
trait Ear: Send {
    fn hear(&mut self, buf: &mut [u8], wait: Duration) -> DeviceResult<usize>;
    /// Gets the feature report whose id is `buf[0]`.
    fn get(&mut self, buf: &mut [u8]) -> DeviceResult<usize>;
}

struct ReadHalf<I>(I);

impl<I: HidIo> Ear for ReadHalf<I> {
    fn hear(&mut self, buf: &mut [u8], wait: Duration) -> DeviceResult<usize> {
        self.0.read_timeout(buf, wait.as_millis() as i32)
    }

    fn get(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.0.get_feature_report(buf)
    }
}

struct Meter<E> {
    ear: E,
    info: DeviceInfo,
    layout: Layout,
    values: Vec<SensorReading>,
    /// When the newest report came, or was first waited for.
    heard: Instant,
}

impl<E: Ear> Meter<E> {
    fn open(ear: E, layout: Layout, info: DeviceInfo) -> DeviceResult<Self> {
        let mut m = Self {
            ear,
            info,
            layout,
            values: Vec::new(),
            heard: Instant::now(),
        };
        let first = m.next(FIRST)?.ok_or(DeviceError::Timeout)?;
        let number = |at| u32::from(m.layout.number(&first, at));
        if let Some(at) = m.layout.serial
            && m.info.serial.is_none()
        {
            let (a, b) = (number(at), number(at + 2));
            m.info.serial = (a != 0 || b != 0).then(|| format!("{a:05}-{b:05}"));
        }
        m.info.firmware = m.layout.firmware.map(|at| number(at).to_string());
        m.take(&first);
        Ok(m)
    }

    fn take(&mut self, r: &[u8]) {
        self.values = self.layout.values(r, &self.info);
        self.heard = Instant::now();
    }

    /// The newest report there is; with none there, the first within `wait`.
    fn next(&mut self, wait: Duration) -> DeviceResult<Option<Vec<u8>>> {
        let mut buf = vec![0u8; 4096];
        if let Some(id) = self.layout.feature {
            buf.truncate(self.layout.len.unwrap_or(64));
            buf[0] = id;
            let n = self.ear.get(&mut buf)?;
            buf.truncate(n);
            return Ok(self.layout.fits(&buf).then_some(buf));
        }
        let deadline = Instant::now() + wait;
        let mut newest = None;
        for _ in 0..WAITING {
            let left = match newest {
                Some(_) => Duration::ZERO,
                None => deadline.saturating_duration_since(Instant::now()),
            };
            match self.ear.hear(&mut buf, left) {
                Ok(n) if self.layout.fits(&buf[..n]) => newest = Some(buf[..n].to_vec()),
                Ok(_) => {}
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(newest)
    }
}

impl<E: Ear> Source for Meter<E> {
    fn facts(&self) -> candela_core::Facts {
        let coolant = self.layout.fields.iter().any(|f| f.key == "coolant");
        candela_core::Facts { coolant, ..Default::default() }
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        vec!["Untested. Read only: set its fans, pumps and lights in aquasuite.".into()]
    }

    fn wake(&mut self) -> DeviceResult<()> {
        // What came before a sleep is old.
        self.values.clear();
        while self.next(Duration::ZERO)?.is_some() && self.layout.feature.is_none() {}
        self.heard = Instant::now();
        Ok(())
    }

    fn read(&mut self) -> DeviceResult<()> {
        match self.next(Duration::ZERO)? {
            Some(r) => self.take(&r),
            None if self.heard.elapsed() >= FIRST => {
                self.values.clear();
                return Err(DeviceError::Timeout);
            }
            None => {}
        }
        Ok(())
    }

    fn sensors(&self) -> Vec<SensorReading> {
        self.values.clone()
    }
}

/// Whether Linux's own driver has the device at `hidraw` (`/dev/hidrawN`): then an
/// hwmon device hangs off its HID device. `class` is `/sys/class/hidraw`.
#[cfg(any(target_os = "linux", test))]
fn kernel_has(class: &std::path::Path, hidraw: &str) -> bool {
    std::path::Path::new(hidraw)
        .file_name()
        .and_then(|node| std::fs::read_dir(class.join(node).join("device/hwmon")).ok())
        .is_some_and(|mut entries| entries.next().is_some())
}

/// Opens the interface that has the device's report.
pub fn open(api: &HidApi, found: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_device(api, found, entry), Vec::new())
}

fn open_device(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let pid = found.product_id();
    let layout = layout(pid)
        .filter(|_| found.vendor_id() == VID && entry.pid == Some(pid))
        .ok_or_else(|| format!("{DRIVER}: opens each id only as itself"))?;
    let key = hid_util::physical_key(found);
    let interfaces: Vec<&hidapi::DeviceInfo> = api
        .device_list()
        .filter(|i| entry.matches(i) && hid_util::physical_key(i) == key)
        // Never a keyboard's or a mouse's.
        .filter(|i| !(i.usage_page() == 1 && matches!(i.usage(), 2 | 6)))
        .collect();
    #[cfg(target_os = "linux")]
    if interfaces.iter().any(|i| {
        let class = std::path::Path::new("/sys/class/hidraw");
        kernel_has(class, &i.path().to_string_lossy())
    }) {
        return Err(
            "Linux's own driver has this device, so Candela leaves it alone; its values are on \
             the Sensors page already"
                .into(),
        );
    }
    let mut why = String::from("none of its interfaces can be read");
    for i in interfaces {
        let io = match hid_util::open_device(api, i) {
            Ok(io) => io,
            Err(e) => {
                why = e;
                continue;
            }
        };
        if let Err(e) = report_descriptor(&io).and_then(|d| check_descriptor(&d, &layout)) {
            why = e;
            continue;
        }
        let kind = match pid {
            0xF00E | 0xF00B | 0xF0B6 => DeviceKind::Cooler,
            _ => DeviceKind::Controller,
        };
        let id = hid_util::device_id(DRIVER, found);
        let info = describe(found, id, (VENDOR, entry.name), kind, DRIVER);
        let m = Meter::open(ReadHalf(io), layout, info)
            .map_err(|e| format!("{VENDOR} {}: {e}", entry.name))?;
        return Ok(Box::new(ReadOnly::new(m)));
    }
    Err(why)
}

/// The report that is read must have the length of section 4 (or, where that isn't
/// given, hold every value).
fn check_descriptor(desc: &[u8], layout: &Layout) -> Result<(), String> {
    let (kind, id) = match layout.feature {
        Some(id) => (Kind::Feature, id),
        None => (Kind::Input, STATUS),
    };
    let len = report_len(desc, kind, id);
    let good = match layout.len {
        Some(want) => len == Some(want),
        None => len.is_some_and(|l| l >= layout.needs()),
    };
    good.then_some(())
        .ok_or_else(|| format!("its report {id:02X} ({len:?} bytes) isn't this device's"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{test_info, value};

    /// A report of `len` bytes, 01 first, with `parts` at their offsets.
    fn report(len: usize, parts: &[(usize, &[u8])]) -> Vec<u8> {
        let mut r = vec![0u8; len];
        r[0] = STATUS;
        for (at, bytes) in parts {
            r[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        r
    }

    fn quadro() -> Vec<u8> {
        report(
            0xDC,
            &[
                (0x03, &[0x30, 0x39, 0xD4, 0x31]),
                (0x34, &[0x0B, 0xB8, 0x7F, 0xFF, 0x7F, 0xFF, 0x7F, 0xFF]),
                (0x6E, &[0x02, 0x58]),
                (
                    0x70,
                    &[0x13, 0x88, 0x04, 0xB0, 0x00, 0x64, 0x00, 0x78, 0x03, 0xE8],
                ),
            ],
        )
    }

    fn opened(pid: u16, first: Vec<u8>) -> (Meter<ReadHalf<MockIo>>, MockIo) {
        let mock = MockIo::new();
        let l = layout(pid).unwrap();
        if l.feature.is_some() {
            mock.push_feature_reply(first);
        } else {
            mock.push_reply(first);
        }
        let m = Meter::open(ReadHalf(mock.clone()), l, test_info(DRIVER)).unwrap();
        (m, mock)
    }

    #[test]
    fn a_quadro_is_read_as_section_13_says() {
        let (m, _) = opened(0xF00D, quadro());
        assert_eq!(m.info.serial.as_deref(), Some("12345-54321"));
        let s = m.sensors();
        for (key, want) in [
            ("temperature1", Some(30.0)),
            ("temperature2", None),
            ("temperature4", None),
            ("flow", Some(60.0)),
            ("fan1_duty", Some(50.0)),
            ("fan1_voltage", Some(12.0)),
            ("fan1_current", Some(0.1)),
            ("fan1_power", Some(1.2)),
            ("fan1_speed", Some(1000.0)),
        ] {
            assert_eq!(value(&s, key), want, "{key}");
        }
        let flow = s.iter().find(|s| s.id.ends_with("/flow")).unwrap();
        assert_eq!(flow.unit, "l/h");
    }

    #[test]
    fn a_d5_next_is_read_as_section_13_says() {
        let pump = [0x17, 0x70, 0x04, 0xB0, 0x01, 0xF4, 0x02, 0x58, 0x0E, 0x10];
        let r = report(0x9E, &[(0x57, &[0x0C, 0x80]), (0x6C, &pump)]);
        let (m, _) = opened(0xF00E, r);
        let s = m.sensors();
        for (key, want) in [
            ("coolant", 32.0),
            ("pump_duty", 60.0),
            ("pump_voltage", 12.0),
            ("pump_current", 0.5),
            ("pump_power", 6.0),
            ("pump_speed", 3600.0),
        ] {
            assert_eq!(value(&s, key), Some(want), "{key}");
        }
    }

    #[test]
    fn the_old_devices_send_the_low_byte_first() {
        let mut r = vec![0u8; 0x76];
        r[0] = 2;
        (r[0x2B], r[0x2C]) = (0xB8, 0x0B);
        (r[0x2D], r[0x2E]) = (0xFF, 0x7F);
        (r[0x23], r[0x24]) = (0x58, 0x02);
        let (mut m, mock) = opened(0xF003, r.clone());
        let s = m.sensors();
        assert_eq!(value(&s, "temperature1"), Some(30.0));
        assert_eq!(value(&s, "temperature2"), None);
        assert_eq!(value(&s, "flow"), Some(60.0));
        r[0x24] = 0;
        mock.push_feature_reply(r);
        m.read().unwrap();
        assert_eq!(value(&m.sensors(), "flow"), Some(8.8));
    }

    #[test]
    fn nothing_is_ever_sent() {
        for d in SUPPORTED {
            let pid = d.pid.unwrap();
            let l = layout(pid).unwrap();
            let mut r = report(l.len.unwrap_or(0x200), &[]);
            r[0] = l.feature.unwrap_or(STATUS);
            let (m, mock) = opened(pid, r.clone());
            let mut dev = ReadOnly::new(m);
            for _ in 0..4 {
                mock.push_reply(r.clone());
                mock.push_feature_reply(r.clone());
            }
            dev.start().unwrap();
            dev.keepalive().unwrap();
            dev.sensor_readings();
            dev.stop().unwrap();
            dev.start().unwrap();
            assert!(dev.fan_channels().is_empty());
            assert!(
                dev.set_fan("fan1", candela_core::FanSet::Duty(50.0))
                    .is_err()
            );
            assert!(mock.writes().is_empty() && mock.features().is_empty());
            assert!(mock.control_outputs().is_empty() && mock.sequence().is_empty());
        }
    }

    #[test]
    fn the_newest_report_counts_and_old_ones_end() {
        let (mut m, mock) = opened(0xF00D, quadro());
        let mut later = quadro();
        later[0x35] = 0xC2;
        mock.push_reply(quadro());
        // Another report, and one that was cut.
        mock.push_reply(vec![2; 0xDC]);
        mock.push_reply(later);
        mock.push_reply(quadro()[..0x80].to_vec());
        m.read().unwrap();
        assert_eq!(value(&m.sensors(), "temperature1"), Some(30.1));
        // One that is late doesn't clear anything; three seconds do.
        m.read().unwrap();
        assert!(!m.sensors().is_empty());
        m.heard -= FIRST;
        assert!(matches!(m.read(), Err(DeviceError::Timeout)));
        assert!(m.sensors().is_empty());
    }

    #[test]
    fn every_layout_fits_its_report_and_names_each_value_once() {
        for d in SUPPORTED {
            let l = layout(d.pid.unwrap()).unwrap();
            assert!(l.len.is_none_or(|n| l.needs() <= n), "{}", d.name);
            let mut keys: Vec<&str> = l.fields.iter().map(|f| f.key.as_str()).collect();
            let mut places: Vec<usize> = l.fields.iter().map(|f| f.at).collect();
            keys.sort_unstable();
            keys.dedup();
            places.sort_unstable();
            places.dedup();
            assert_eq!((keys.len(), places.len()), (l.fields.len(), l.fields.len()));
            assert!(places.windows(2).all(|w| w[1] >= w[0] + 2), "{}", d.name);
        }
        assert_eq!(layout(0xF011).unwrap().fields.len(), 4 + 16 + 8 * 5 + 1);
    }

    #[test]
    fn an_interface_without_the_report_is_left_alone() {
        let desc = |id: u8, bytes: u16| {
            let [lo, hi] = bytes.to_le_bytes();
            vec![
                0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, id, 0x15, 0x00, 0x26, 0xFF, 0x00,
                0x75, 0x08, 0x96, lo, hi, 0x09, 0x01, 0x81, 0x02, 0xC0,
            ]
        };
        let l = layout(0xF00D).unwrap();
        assert!(check_descriptor(&desc(1, 0xDB), &l).is_ok());
        assert!(check_descriptor(&desc(1, 8), &l).is_err());
        assert!(check_descriptor(&desc(3, 0xDB), &l).is_err());
        // A Leakshield's length isn't known: its values must be in it.
        let l = layout(0xF014).unwrap();
        assert!(check_descriptor(&desc(1, 0x140), &l).is_ok());
        assert!(check_descriptor(&desc(1, 0x100), &l).is_err());
    }

    #[test]
    fn a_device_the_kernel_reads_is_left_to_it() {
        let root = std::env::temp_dir().join(format!("candela-aqua-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("hidraw3/device/hwmon/hwmon7")).unwrap();
        std::fs::create_dir_all(root.join("hidraw4/device")).unwrap();
        assert!(kernel_has(&root, "/dev/hidraw3"));
        assert!(!kernel_has(&root, "/dev/hidraw4"));
        assert!(!kernel_has(&root, "/dev/hidraw5"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
