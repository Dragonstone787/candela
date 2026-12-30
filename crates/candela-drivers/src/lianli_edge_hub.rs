//! Lian Li Edge Hub Advanced (`39b0:0101`), read-only: its identity and the three
//! temperatures it measures (the two GPU power connectors and the air in the hub).
//!
//! **Experimental**, untested on real hardware (lian-li-linux, too, says its sensor
//! accuracy isn't confirmed on hardware). Ported from lian-li-linux
//! (<https://github.com/sgtaziz/lian-li-linux>, commit 09b7ffecc8):
//! `crates/lianli-devices/src/edge_hub.rs`. Its licence:
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2026 sgtaziz
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.
//! ```
//!
//! # The protocol
//!
//! The hub is opened on its HID interface, as lian-li-linux does (without a
//! usage-page filter). A request is a 65-byte output report `01 cmd 00…`, and
//! lian-li-linux sends only three, all reads: `02` product information (type,
//! subtype, firmware major and minor), `05` the serial number (12 ASCII bytes) and
//! `01` the temperatures. The hub answers with input report `01 cmd …`: the payload
//! length big-endian at bytes 9-10 (at most 54), the payload from byte 11. The
//! temperatures are three pairs of an integer and a fraction byte written as
//! decimal digits (12 means .12, 5 means .5, 125 means .125), then a flag per
//! reading that marks it abnormal.
//!
//! Candela reads the product information (it must answer) and the serial number
//! when it opens the hub, and the temperatures as device sensors, about once a
//! second (after failed reads, as lian-li-linux does, up to five seconds apart). An
//! abnormal reading, or one that failed, is left out rather than shown as 0 °C.
//!
//! # What is never sent
//!
//! Every request but those three: [`allowed`] refuses any other report, so no fan,
//! lighting or firmware command can go out. The hub has no lighting Candela drives.

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, OutputMode, Rgb,
    SensorKind, SensorReading, SleepLighting, ZoneInfo,
};
use hidapi::HidApi;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "lianli_edge_hub";

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "Lian Li",
    name: "Edge Hub Advanced",
    vid: 0x39B0,
    pid: Some(0x0101),
    interface: None,
    usage_page: None,
    usage: None,
    collection: None,
    experimental: true,
}];

const REPORT_ID: u8 = 0x01;
const PACKET_LEN: usize = 65;
/// The hub's requests: temperatures, product information, serial number.
const CMD_TEMPERATURES: u8 = 1;
const CMD_PRODUCT: u8 = 2;
const CMD_SERIAL: u8 = 5;
/// The longest payload a reply may announce.
const MAX_PAYLOAD: usize = 54;
/// How long a reply is waited for (lian-li-linux's).
const REPLY_TIMEOUT_MS: i32 = 500;
/// Replies read while waiting for the one to a request.
const MAX_REPLIES: usize = 8;
/// After failed reads the next waits a second per failure, up to five
/// (lian-li-linux's back-off).
const RETRY_STEP: Duration = Duration::from_secs(1);
const RETRY_MAX: u32 = 5;

/// The temperatures, in the order of the reply: sensor id suffix and label.
const READINGS: [(&str, &str); 3] = [
    ("gpu2_connector", "GPU 2 connector"),
    ("gpu1_connector", "GPU 1 connector"),
    ("hub_ambient", "Hub ambient"),
];

/// The request for `cmd`: `01 cmd`, zero padded to 65 bytes.
fn request(cmd: u8) -> [u8; PACKET_LEN] {
    let mut p = [0u8; PACKET_LEN];
    p[0] = REPORT_ID;
    p[1] = cmd;
    p
}

/// The allow-list: only the three read requests, byte for byte. Checked right
/// before the only write ([`Link::send`]).
fn allowed(p: &[u8]) -> Result<(), String> {
    let ok = [CMD_TEMPERATURES, CMD_PRODUCT, CMD_SERIAL]
        .iter()
        .any(|&cmd| p == request(cmd));
    if ok {
        return Ok(());
    }
    let head: Vec<String> = p.iter().take(4).map(|b| format!("{b:02X}")).collect();
    Err(format!(
        "refused to send {} ({} bytes): not a read request of this driver",
        head.join(" "),
        p.len()
    ))
}

/// A reply's payload: `None` unless it answers `cmd` and holds the payload it
/// announces.
fn payload(reply: &[u8], cmd: u8) -> Option<&[u8]> {
    if reply.len() < 11 || reply[0] != REPORT_ID || reply[1] != cmd {
        return None;
    }
    let len = usize::from(u16::from_be_bytes([reply[9], reply[10]]));
    if len > MAX_PAYLOAD {
        return None;
    }
    reply.get(11..11 + len)
}

/// The three temperatures in °C, `None` for an abnormal one; `None` for a payload
/// that is too short.
fn temperatures(payload: &[u8]) -> Option<[Option<f64>; 3]> {
    if payload.len() < 9 {
        return None;
    }
    Some(std::array::from_fn(|i| {
        let fraction = payload[i * 2 + 1];
        // Decimal digits, not fixed point (lian-li-linux).
        let scale = match fraction {
            0..10 => 10.0,
            10..100 => 100.0,
            _ => 1000.0,
        };
        (payload[6 + i] == 0).then(|| f64::from(payload[i * 2]) + f64::from(fraction) / scale)
    }))
}

/// The firmware version from the product information (`major.minor`, the minor in
/// two digits).
fn firmware(product: &[u8]) -> Option<String> {
    match *product {
        [_, _, major, minor, ..] => Some(format!("{major}.{minor:02}")),
        _ => None,
    }
}

/// The serial number: the first 12 bytes as ASCII, without padding.
fn serial(payload: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(payload.get(..12)?).ok()?;
    let text = text.trim_matches(char::from(0)).trim();
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic() || b == b' '))
        .then(|| text.to_string())
}

/// Opens the hub and reads who it is. Nothing but read requests is ever sent.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let dev = hid_util::open_device(api, info)?;
    let device_info = DeviceInfo {
        id: hid_util::port_id(DRIVER, info),
        name: entry.name.to_string(),
        vendor: entry.vendor.to_string(),
        kind: DeviceKind::Controller,
        driver: DRIVER.to_string(),
        location: info.path().to_string_lossy().into_owned(),
        serial: None,
        firmware: None,
        product: None,
    };
    let hub = EdgeHub::open(Link { io: dev }, device_info)
        .map_err(|e| format!("{}: no product information: {e}", entry.name))?;
    Ok(Box::new(hub))
}

/// The hub's handle, through which every report passes the allow-list.
struct Link<I> {
    io: I,
}

impl<I: HidIo> Link<I> {
    /// The only write: `p` goes out if [`allowed`] lets it.
    fn send(&mut self, p: &[u8]) -> DeviceResult<()> {
        allowed(p).map_err(DeviceError::Protocol)?;
        self.io.write(p)?;
        Ok(())
    }

    /// Asks for `cmd` and returns the payload of the reply that answers it.
    fn read(&mut self, cmd: u8) -> DeviceResult<Vec<u8>> {
        self.send(&request(cmd))?;
        for _ in 0..MAX_REPLIES {
            let mut buf = [0u8; PACKET_LEN];
            let n = self.io.read_timeout(&mut buf, REPLY_TIMEOUT_MS)?;
            if n > 1 && buf[1] == cmd {
                return payload(&buf[..n], cmd)
                    .map(<[u8]>::to_vec)
                    .ok_or_else(|| DeviceError::Protocol(format!("malformed reply to {cmd:02X}")));
            }
        }
        Err(DeviceError::Protocol(format!("no reply to {cmd:02X}")))
    }
}

/// The hub.
struct EdgeHub<I> {
    link: Link<I>,
    info: DeviceInfo,
    failures: u32,
    retry_at: Option<Instant>,
}

impl<I: HidIo> EdgeHub<I> {
    /// Reads the product information (the hub must answer) and the serial number.
    fn open(mut link: Link<I>, mut info: DeviceInfo) -> DeviceResult<Self> {
        let product = link.read(CMD_PRODUCT)?;
        info.firmware = Some(
            firmware(&product)
                .ok_or_else(|| DeviceError::Protocol("short product information".into()))?,
        );
        info.serial = link.read(CMD_SERIAL).ok().and_then(|s| serial(&s));
        tracing::info!(
            "{}: product type {:?}, firmware {:?}",
            info.name,
            product.get(..2),
            info.firmware
        );
        Ok(Self {
            link,
            info,
            failures: 0,
            retry_at: None,
        })
    }
}

impl<I: HidIo> Device for EdgeHub<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            output: OutputMode::EffectsOnly,
            keepalive_ms: None,
            notes: vec![
                "Experimental: not yet tested on real hardware.".into(),
                "Read-only: Candela shows the hub's three temperatures (GPU 1 and GPU 2 \
                 connectors, hub ambient) as sensors and sends nothing else."
                    .into(),
            ],
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.is_empty() {
            Ok(())
        } else {
            Err(DeviceError::Unsupported("the hub has no lighting".into()))
        }
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        if self.retry_at.is_some_and(|t| Instant::now() < t) {
            return Vec::new();
        }
        let read = self.link.read(CMD_TEMPERATURES);
        let Some(values) = read.as_deref().ok().and_then(temperatures) else {
            tracing::debug!("{}: temperature read failed: {read:?}", self.info.name);
            self.failures = (self.failures + 1).min(RETRY_MAX);
            self.retry_at = Some(Instant::now() + RETRY_STEP * self.failures);
            return Vec::new();
        };
        self.failures = 0;
        self.retry_at = None;
        READINGS
            .iter()
            .zip(values)
            .filter_map(|(&(key, label), value)| {
                Some(SensorReading::new(
                    format!("{}/{key}", self.info.id),
                    self.info.name.clone(),
                    SensorKind::Temperature,
                    label,
                    value?,
                ))
            })
            .collect()
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("Candela drives no lighting on this device.")
    }

    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use std::collections::HashSet;

    fn test_info() -> DeviceInfo {
        DeviceInfo {
            id: "lianli_edge_hub:test".into(),
            name: "Edge Hub Advanced".into(),
            vendor: "Lian Li".into(),
            kind: DeviceKind::Controller,
            driver: DRIVER.into(),
            location: "mock".into(),
            serial: None,
            firmware: None,
            product: None,
        }
    }

    /// The hub's reply to `cmd` with `data` as its payload.
    fn reply(cmd: u8, data: &[u8]) -> Vec<u8> {
        let mut r = vec![0u8; PACKET_LEN];
        r[0] = 0x01;
        r[1] = cmd;
        r[9..11].copy_from_slice(&(data.len() as u16).to_be_bytes());
        r[11..11 + data.len()].copy_from_slice(data);
        r
    }

    /// A hub opened on a mock that answered both identity requests, the log cleared.
    fn hub() -> (EdgeHub<MockIo>, MockIo) {
        let mock = MockIo::new();
        mock.push_reply(reply(2, &[0x10, 0x01, 1, 5]));
        mock.push_reply(reply(5, b"LL2024EH0001"));
        let hub = EdgeHub::open(Link { io: mock.clone() }, test_info()).unwrap();
        mock.clear();
        (hub, mock)
    }

    #[test]
    fn the_table_has_the_hub_experimental() {
        assert_eq!(SUPPORTED.len(), 1);
        let e = SUPPORTED[0];
        assert_eq!((e.vid, e.pid, e.usage_page), (0x39B0, Some(0x0101), None));
        assert!(e.experimental && e.driver == DRIVER);
    }

    #[test]
    fn opening_reads_the_product_and_serial_and_nothing_else() {
        let mock = MockIo::new();
        mock.push_reply(reply(2, &[0x10, 0x01, 1, 5]));
        mock.push_reply(reply(5, b"LL2024EH0001\0\0"));
        let hub = EdgeHub::open(Link { io: mock.clone() }, test_info()).unwrap();
        assert_eq!(mock.writes(), [request(2).to_vec(), request(5).to_vec()]);
        assert_eq!(hub.info.firmware.as_deref(), Some("1.05"));
        assert_eq!(hub.info.serial.as_deref(), Some("LL2024EH0001"));
        assert!(hub.zones().is_empty());
        assert_eq!(hub.capabilities().output, OutputMode::EffectsOnly);
        // Without a serial number it opens all the same; without the product, not.
        let mock = MockIo::new();
        mock.push_reply(reply(2, &[0x10, 0x01, 2, 10]));
        let hub = EdgeHub::open(Link { io: mock }, test_info()).unwrap();
        assert_eq!(
            (hub.info.firmware.as_deref(), hub.info.serial.as_deref()),
            (Some("2.10"), None)
        );
        assert!(EdgeHub::open(Link { io: MockIo::new() }, test_info()).is_err());
        let short = MockIo::new();
        short.push_reply(reply(2, &[0x10, 0x01, 2]));
        assert!(EdgeHub::open(Link { io: short }, test_info()).is_err());
    }

    #[test]
    fn temperatures_keep_their_decimal_digits_and_abnormal_ones_are_left_out() {
        let (mut hub, mock) = hub();
        mock.push_reply(reply(1, &[25, 12, 34, 5, 18, 125, 0, 1, 0]));
        let r = hub.sensor_readings();
        assert_eq!(mock.writes(), [request(1).to_vec()]);
        let got: Vec<(&str, &str, f64)> = r
            .iter()
            .map(|s| (s.id.as_str(), s.label.as_str(), s.value))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "lianli_edge_hub:test/gpu2_connector",
                    "GPU 2 connector",
                    25.12
                ),
                ("lianli_edge_hub:test/hub_ambient", "Hub ambient", 18.125),
            ]
        );
        assert!(
            r.iter()
                .all(|s| s.kind == SensorKind::Temperature && s.hardware == "Edge Hub Advanced")
        );
        assert_eq!(temperatures(&[0; 8]), None);
        assert_eq!(
            temperatures(&[30, 0, 31, 99, 32, 100, 0, 0, 0]),
            Some([Some(30.0), Some(31.99), Some(32.1)])
        );
    }

    #[test]
    fn a_failed_read_shows_nothing_and_waits_longer_each_time() {
        let (mut hub, mock) = hub();
        assert!(hub.sensor_readings().is_empty(), "no answer");
        assert_eq!(hub.failures, 1);
        mock.push_reply(reply(1, &[25, 0, 25, 0, 25, 0, 0, 0, 0]));
        assert!(
            hub.sensor_readings().is_empty(),
            "waiting a second before the next read"
        );
        assert_eq!(mock.writes().len(), 1);
        hub.retry_at = None;
        assert_eq!(hub.sensor_readings().len(), 3);
        assert_eq!((hub.failures, hub.retry_at), (0, None));
        for _ in 0..7 {
            hub.retry_at = None;
            hub.sensor_readings();
        }
        assert_eq!(hub.failures, RETRY_MAX, "at most five seconds apart");
    }

    #[test]
    fn replies_must_answer_the_request_and_hold_their_payload() {
        let mut r = reply(1, &[0; 9]);
        assert_eq!(payload(&r, 1).map(<[u8]>::len), Some(9));
        assert_eq!(payload(&r, 2), None, "another command's");
        assert_eq!(payload(&r[..19], 1), None, "truncated");
        r[10] = 55;
        assert_eq!(payload(&r, 1), None, "longer than the hub's longest");
        let mut other = reply(1, &[0; 9]);
        other[0] = 2;
        assert_eq!(payload(&other, 1), None, "another report");
        // A stale reply to another request is skipped.
        let (mut hub, mock) = hub();
        mock.push_reply(reply(5, b"LL2024EH0001"));
        mock.push_reply(reply(1, &[40, 0, 41, 0, 42, 0, 0, 0, 0]));
        assert_eq!(hub.sensor_readings().len(), 3);
        assert_eq!(serial(b"\0\0\0\0\0\0\0\0\0\0\0\0"), None);
        assert_eq!(serial(b"short"), None);
    }

    #[test]
    fn only_the_three_read_requests_can_go_out() {
        let known: HashSet<Vec<u8>> = [1, 2, 5].iter().map(|&c| request(c).to_vec()).collect();
        for b0 in 0..=255u8 {
            for b1 in 0..=255u8 {
                for b2 in [0u8, 1, 0xFF] {
                    let mut p = [0u8; PACKET_LEN];
                    p[..3].copy_from_slice(&[b0, b1, b2]);
                    assert_eq!(
                        allowed(&p).is_ok(),
                        known.contains(&p[..]),
                        "{:02X?}",
                        &p[..3]
                    );
                }
            }
        }
        // Other lengths, and data anywhere in the request.
        assert!(allowed(&request(1)[..64]).is_err());
        let mut long = request(1).to_vec();
        long.push(0);
        assert!(allowed(&long).is_err());
        let mut tail = request(2);
        tail[64] = 1;
        assert!(allowed(&tail).is_err());
        // Nothing refused reaches the hub.
        let mock = MockIo::new();
        let mut link = Link { io: mock.clone() };
        assert!(matches!(
            link.send(&request(3)),
            Err(DeviceError::Protocol(_))
        ));
        assert!(mock.writes().is_empty());
    }

    #[test]
    fn it_has_no_lighting() {
        let (mut hub, mock) = hub();
        hub.start().unwrap();
        hub.write_frame(&[]).unwrap();
        assert!(hub.write_frame(&[Rgb::BLACK]).is_err());
        hub.stop().unwrap();
        assert!(mock.writes().is_empty());
        assert!(!hub.sleep_lighting().off_and_dim);
    }
}
