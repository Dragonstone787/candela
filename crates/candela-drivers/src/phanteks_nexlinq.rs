//! Phanteks' NexLinq hubs: what the fans on their ports do. Readings only.
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! description in
//! [`docs/protocols/phanteks-nexlinq.md`](../../../docs/protocols/phanteks-nexlinq.md)
//! and Candela's own code alone; section numbers in comments are that description's.
//!
//! What it drives: the speed and duty of each port of the NexLinq Hub, the Hub V2
//! and the V3 case controller, and whether a port follows the motherboard.
//!
//! The protocol in short: HID output report 01 of 64 bytes, answered by input report
//! 01 with the same command byte. A heartbeat goes out once a second; its answer is
//! the state of the fans.
//!
//! The quirks:
//!
//! - **No fan speed is set.** The hub may write the fan setting to its memory
//!   (question 1), so it can't go out: [`allowed`] knows the heartbeat and the
//!   product information, checked right before the only write.
//! - The heartbeat carries the CPU's and GPU's temperature, which the hub's own
//!   curves follow: the service tells them ([`Source::tell_temperatures`]). For one
//!   that is missing, makes no sense or is older than [`OLD`] it sends 100 °C (section
//!   8: full speed when the temperature is lost), and so does the last heartbeat, as
//!   nobody knows how long the hub goes by it. A port that follows the motherboard
//!   isn't affected.
//! - Its lamps are a HID collection of their own and stay with
//!   [`crate::hid_lamparray`]: this driver only takes the other one
//!   ([`crate::BESIDE_LAMPS`]).
//! - The ids are a chip maker's, so the reports are checked before anything is sent,
//!   and the three firmware loader ids aren't in the table.

use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo};
use crate::laptop_usb::{refused, report_len};
use crate::read_only::{ReadOnly, Source, answer, describe, drain, report_descriptor, sensor};
use crate::{Opened, SupportedDevice};
use candela_core::{Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult};
use candela_core::{SensorKind, SensorReading};
use hidapi::HidApi;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "phanteks_nexlinq";
const VENDOR: &str = "Phanteks";
const VID: u16 = 0x0416;

/// How long an answer may take; the description gives no time.
const ANSWER: Duration = Duration::from_millis(500);
/// Between the first heartbeat and the next message (section 7).
const GAP: Duration = Duration::from_millis(50);
/// The bytes of a report with its id.
const REPORT: usize = 64;
/// Ports in one answer, at most.
const PORTS: usize = 3;
/// Speeds from here on are wrong readings (section 6).
const RPM_WRONG: u16 = 5000;
/// Sent for a temperature that isn't known (the module documentation says why), and
/// the highest one.
const HOT: u8 = 100;
/// Temperatures the service told this long ago don't count any more. (It tells them
/// every second; a slow device may hold it up for three.)
const OLD: Duration = Duration::from_secs(5);

/// A temperature as the heartbeat carries it.
fn degrees(t: Option<f32>) -> u8 {
    // 0 °C or below is a missing sensor's value, not a PC's.
    t.filter(|t| (1.0..=f32::from(HOT)).contains(t))
        .map_or(HOT, |t| t.ceil() as u8)
}

/// The program's state in the heartbeat (section 4).
const CONNECTED: u8 = 1;
const RUNNING: u8 = 0;
const CLOSING: u8 = 2;

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface: Some(2),
        // Not known (question 4); the lamps' collection never matches.
        usage_page: None,
        usage: None,
        collection: Some(1),
        experimental: true,
    }
}

/// Only these ids: the vendor id is the chip maker's.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x7377, "NexLinq Hub"),
    entry(0x7378, "NexLinq Hub V2"),
    entry(0x737F, "V3 case controller"),
];

/// A hub's command bytes and the length of its heartbeat's data (section 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Model {
    heartbeat: u8,
    product: u8,
    data: u8,
}

fn model(pid: u16) -> Option<Model> {
    let (heartbeat, product, data) = match pid {
        0x7377 => (0xBC, 0xAD, 5),
        0x7378 => (0xCC, 0x9D, 5),
        0x737F => (0xCC, 0x9D, 6),
        _ => return None,
    };
    Some(Model {
        heartbeat,
        product,
        data,
    })
}

impl Model {
    fn heartbeat(self, state: u8, cpu: u8, gpu: u8) -> [u8; REPORT] {
        let mut m = [0u8; REPORT];
        m[..8].copy_from_slice(&[1, self.heartbeat, state, 0, 0, self.data, cpu, gpu]);
        m
    }

    fn product(self) -> [u8; REPORT] {
        let mut m = [0u8; REPORT];
        m[..2].copy_from_slice(&[1, self.product]);
        m
    }

    /// The allow-list: the three heartbeats, with temperatures from 1 to [`HOT`], and
    /// the product information.
    fn allowed(self, report: &[u8]) -> Result<(), String> {
        let beats = |r: &[u8]| {
            let (state, cpu, gpu) = (r[2], r[6], r[7]);
            [CONNECTED, RUNNING, CLOSING].contains(&state)
                && [cpu, gpu].iter().all(|t| (1..=HOT).contains(t))
                && r == self.heartbeat(state, cpu, gpu)
        };
        let known = report == self.product() || (report.len() == REPORT && beats(report));
        known
            .then_some(())
            .ok_or_else(|| refused(report, "not a heartbeat or a product query"))
    }
}

/// One port as the hub reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Port {
    number: u8,
    follows_board: bool,
    rpm: Option<u16>,
    duty: u8,
}

/// The ports in an answer to a heartbeat. `None`: it isn't one.
fn ports(m: Model, r: &[u8]) -> Option<Vec<Port>> {
    let len = usize::from(*r.get(5)?);
    if r[..2] != [1, m.heartbeat] || len == 0 || len % 4 != 0 || len > 4 * PORTS {
        return None;
    }
    r.get(6..6 + len)?
        .chunks_exact(4)
        .map(|p| {
            let number = p[0] & 0x0F;
            let rpm = u16::from_be_bytes([p[1], p[2]]);
            (usize::from(number) < PORTS && p[3] <= 100).then_some(Port {
                number,
                follows_board: p[0] & 0x40 != 0,
                rpm: (rpm < RPM_WRONG).then_some(rpm),
                duty: p[3],
            })
        })
        .collect()
}

/// The version in the product text: its last comma-separated field (section 10).
fn version(r: &[u8]) -> Option<String> {
    let len = usize::from(*r.get(5)?);
    let text = std::str::from_utf8(r.get(6..(6 + len).min(r.len()))?).ok()?;
    let fields: Vec<&str> = text
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .split(',')
        .collect();
    let v = fields.get(5)?.trim();
    (!v.is_empty() && v.chars().all(|c| c.is_ascii_graphic())).then(|| v.to_string())
}

struct Hub<I> {
    io: I,
    model: Model,
    info: DeviceInfo,
    ports: Vec<Port>,
    /// The CPU's and the GPU's temperature, and when the service told them.
    told: Option<(Option<f32>, Option<f32>, Instant)>,
}

impl<I: HidIo> Hub<I> {
    fn open(io: I, model: Model, info: DeviceInfo) -> DeviceResult<Self> {
        let mut hub = Self {
            io,
            model,
            info,
            ports: Vec::new(),
            told: None,
        };
        hub.wake()?;
        hub.read()?;
        Ok(hub)
    }

    fn send(&mut self, report: [u8; REPORT]) -> DeviceResult<()> {
        self.model.allowed(&report).map_err(DeviceError::Protocol)?;
        self.io.write(&report).map(|_| ())
    }

    fn beat(&mut self, state: u8) -> DeviceResult<()> {
        let (cpu, gpu) = match self.told {
            Some((cpu, gpu, at)) if state != CLOSING && at.elapsed() < OLD => (cpu, gpu),
            _ => (None, None),
        };
        self.send(self.model.heartbeat(state, degrees(cpu), degrees(gpu)))
    }
}

impl<I: HidIo> Source for Hub<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        vec![
            "Untested. Candela only reads its fans: whether the hub would save each speed is \
             not known."
                .into(),
            "Ports on a temperature curve of NexLinq follow the CPU and GPU temperatures \
             Candela sends; without one, and after Candela stops, they run at full speed."
                .into(),
            "Quit NexLinq while Candela runs.".into(),
        ]
    }

    /// Section 8.
    fn stale(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn wake(&mut self) -> DeviceResult<()> {
        self.beat(CONNECTED)?;
        std::thread::sleep(GAP);
        drain(&mut self.io)?;
        self.send(self.model.product())?;
        let product = self.model.product;
        // Only for the version: a hub that says nothing here still has its fans read.
        match answer(&mut self.io, ANSWER, |r| {
            r.starts_with(&[1, product]).then(|| version(r))
        }) {
            Ok(v) => self.info.firmware = v,
            Err(DeviceError::Timeout) => {}
            Err(e) => return Err(e),
        }
        Ok(())
    }

    fn read(&mut self) -> DeviceResult<()> {
        drain(&mut self.io)?;
        self.beat(RUNNING)?;
        let model = self.model;
        self.ports = answer(&mut self.io, ANSWER, |r| ports(model, r))?;
        Ok(())
    }

    fn sensors(&self) -> Vec<SensorReading> {
        let mut out = Vec::new();
        for p in &self.ports {
            let n = p.number + 1;
            let from = if p.follows_board {
                " (motherboard)"
            } else {
                ""
            };
            if let Some(rpm) = p.rpm {
                out.push(sensor(
                    &self.info,
                    &format!("port{n}_speed"),
                    SensorKind::Fan,
                    format!("Port {n}"),
                    f64::from(rpm),
                ));
            }
            out.push(sensor(
                &self.info,
                &format!("port{n}_duty"),
                SensorKind::Load,
                format!("Port {n} duty{from}"),
                f64::from(p.duty),
            ));
        }
        out
    }

    fn tell_temperatures(&mut self, cpu: Option<f32>, gpu: Option<f32>) {
        self.told = Some((cpu, gpu, Instant::now()));
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.beat(CLOSING)
    }
}

/// Opens the fan collection of a hub once its reports fit.
pub fn open(api: &HidApi, found: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_device(api, found, entry), Vec::new())
}

fn open_device(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let model = model(found.product_id())
        .filter(|_| found.vendor_id() == VID && entry.pid == Some(found.product_id()))
        .ok_or_else(|| format!("{DRIVER}: opens each id only as itself"))?;
    let io = hid_util::open_device(api, found)?;
    check_descriptor(&report_descriptor(&io)?)?;
    let id = hid_util::device_id(DRIVER, found);
    let info = describe(
        found,
        id,
        (VENDOR, entry.name),
        DeviceKind::Controller,
        DRIVER,
    );
    let hub = Hub::open(io, model, info).map_err(|e| format!("{VENDOR} {}: {e}", entry.name))?;
    Ok(Box::new(ReadOnly::new(hub)))
}

/// Output and input report 01 with 63 bytes after the id (section 2.1). A longer
/// one isn't filled up: no hub is known to have it.
fn check_descriptor(desc: &[u8]) -> Result<(), String> {
    let lens = [Kind::Output, Kind::Input].map(|k| report_len(desc, k, 1));
    if lens != [Some(REPORT); 2] {
        return Err(format!(
            "its reports ({lens:?}) aren't a NexLinq hub's; Candela sends nothing to it"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Interface;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{Answering, packet, test_info, value};

    const STATUS: &str = "01 CC 00 00 00 0C 00 03 E8 32 41 04 B0 3C 02 00 00 00";

    fn v2(m: &[u8]) -> Vec<Vec<u8>> {
        match m[1] {
            0xCC => vec![packet(STATUS, 64)],
            0x9D => {
                let mut r = vec![1, 0x9D, 0, 0, 0, 29];
                r.extend(b"chip,1.0,type,Phanteks,V2,2.7");
                r.resize(64, 0);
                vec![r]
            }
            _ => Vec::new(),
        }
    }

    #[test]
    fn messages_match_the_golden_packets() {
        let [v1, v2, v3] = [0x7377, 0x7378, 0x737F].map(|p| model(p).unwrap());
        for (got, hex) in [
            (v2.heartbeat(1, 45, 60), "01 CC 01 00 00 05 2D 3C"),
            (v2.heartbeat(0, 45, 60), "01 CC 00 00 00 05 2D 3C"),
            (v2.heartbeat(2, 45, 60), "01 CC 02 00 00 05 2D 3C"),
            (v1.heartbeat(0, 45, 60), "01 BC 00 00 00 05 2D 3C"),
            (v3.heartbeat(0, 45, 60), "01 CC 00 00 00 06 2D 3C"),
            (v2.product(), "01 9D"),
            (v1.product(), "01 AD"),
        ] {
            assert_eq!(got.to_vec(), packet(hex, 64), "{hex}");
        }
    }

    #[test]
    fn a_hub_is_opened_read_and_closed() {
        let io = Answering {
            mock: MockIo::new(),
            rule: v2,
        };
        let hub = Hub::open(io, model(0x7378).unwrap(), test_info(DRIVER)).unwrap();
        let mut d = ReadOnly::new(hub);
        assert_eq!(d.info().firmware.as_deref(), Some("2.7"));
        d.start().unwrap();
        let s = d.sensor_readings();
        assert_eq!(value(&s, "port1_speed"), Some(1000.0));
        assert_eq!(value(&s, "port1_duty"), Some(50.0));
        assert_eq!(value(&s, "port2_speed"), Some(1200.0));
        assert_eq!(value(&s, "port3_speed"), Some(0.0));
        let label = |k: &str| s.iter().find(|s| s.id.ends_with(k)).unwrap().label.clone();
        assert_eq!(label("port1_duty"), "Port 1 duty");
        assert_eq!(label("port2_duty"), "Port 2 duty (motherboard)");
        d.stop().unwrap();
        let hot = |state| packet(&format!("01 CC 0{state} 00 00 05 64 64"), 64);
        assert_eq!(
            d.source.io.mock.writes(),
            [hot(1), packet("01 9D", 64), hot(0), hot(0), hot(2)]
        );
        // After a sleep it says hello again.
        d.source.io.mock.clear();
        d.start().unwrap();
        assert_eq!(d.source.io.mock.writes()[0], hot(1));
    }

    #[test]
    fn the_heartbeat_carries_the_temperatures_it_was_told() {
        let io = Answering {
            mock: MockIo::new(),
            rule: v2,
        };
        let mut hub = Hub::open(io, model(0x7378).unwrap(), test_info(DRIVER)).unwrap();
        let mut beat = |told: Option<(Option<f32>, Option<f32>)>, state| {
            if let Some((cpu, gpu)) = told {
                hub.tell_temperatures(cpu, gpu);
            }
            hub.io.mock.clear();
            hub.beat(state).unwrap();
            let m = hub.io.mock.writes()[0].clone();
            (m[2], m[6], m[7])
        };
        assert_eq!(beat(None, RUNNING), (0, 100, 100), "not told yet");
        // The golden packet's.
        assert_eq!(beat(Some((Some(45.0), Some(60.0))), RUNNING), (0, 45, 60));
        assert_eq!(beat(None, CONNECTED), (1, 45, 60));
        // Rounded up; one of the two missing or senseless.
        assert_eq!(beat(Some((Some(61.2), None)), RUNNING), (0, 62, 100));
        for wrong in [0.0, -5.0, 100.4, 250.0, f32::NAN, f32::INFINITY] {
            let t = Some((Some(wrong), Some(48.0)));
            assert_eq!(beat(t, RUNNING), (0, 100, 48), "{wrong}");
        }
        // The last one: nobody updates it any more.
        assert_eq!(beat(Some((Some(45.0), Some(60.0))), CLOSING), (2, 100, 100));
        // Told too long ago.
        let long_ago = Instant::now().checked_sub(OLD).unwrap();
        hub.told = Some((Some(45.0), Some(60.0), long_ago));
        hub.io.mock.clear();
        hub.beat(RUNNING).unwrap();
        assert_eq!(hub.io.mock.writes()[0][6..8], [100, 100]);
    }

    #[test]
    fn answers_that_make_no_sense_are_not_shown() {
        let m = model(0x7378).unwrap();
        let mut r = packet(STATUS, 64);
        (r[7], r[8]) = (0x13, 0x88);
        assert_eq!(ports(m, &r).unwrap()[0].rpm, None);
        for (at, wrong) in [
            (0, 2),
            (1, 0xBC),
            (5, 13),
            (5, 16),
            (5, 0),
            (6, 5),
            (9, 101),
        ] {
            let mut r = packet(STATUS, 64);
            r[at] = wrong;
            assert_eq!(ports(m, &r), None, "{at}");
        }
        assert_eq!(ports(m, &[]), None);
        // The V3 reports one port.
        let one = packet("01 CC 00 00 00 04 00 03 E8 32", 64);
        assert_eq!(ports(m, &one).unwrap().len(), 1);
    }

    #[test]
    fn nothing_that_sets_something_can_go_out() {
        for pid in [0x7377, 0x7378, 0x737F] {
            let m = model(pid).unwrap();
            for command in 0..=255u8 {
                for state in 0..=3 {
                    let mut r = [0u8; REPORT];
                    r[..8].copy_from_slice(&[1, command, state, 0, 0, m.data, HOT, HOT]);
                    let good = command == m.heartbeat && state <= 2;
                    assert_eq!(m.allowed(&r).is_ok(), good, "{command:02X}");
                }
                let mut r = [0u8; REPORT];
                (r[0], r[1]) = (1, command);
                assert_eq!(m.allowed(&r).is_ok(), command == m.product);
            }
            // The golden fan settings (question 1).
            for hex in [
                "01 81 00 00 00 0C 14 03 00 3C 32 3C 4B 3C 5A 3C 64 3C",
                "01 80 00 00 00 0C 16 03 00 3C 32 3C 4B 3C 5A 3C 64 3C",
                "01 81 00 00 00 0C D5 01 00 1E 32 28 46 3C 5A 64 64 64",
            ] {
                assert!(m.allowed(&packet(hex, 64)).is_err(), "{hex}");
            }
            // Temperatures no PC has would slow the hub's own curves.
            for (cpu, gpu, good) in [
                (45, 60, true),
                (1, 100, true),
                (0, 60, false),
                (45, 101, false),
            ] {
                let mut r = m.heartbeat(RUNNING, cpu, gpu);
                assert_eq!(m.allowed(&r).is_ok(), good, "{cpu} {gpu}");
                r[8] = 1;
                assert!(m.allowed(&r).is_err());
            }
        }
        for loader in [0x3F0C, 0x3F10, 0x3F19] {
            assert!(model(loader).is_none());
            assert!(!SUPPORTED.iter().any(|d| d.pid == Some(loader)));
        }
    }

    #[test]
    fn its_lamps_stay_with_the_lamparray_driver() {
        for d in SUPPORTED {
            let part = |number, page, usage, collection| {
                let i = Interface {
                    vid: VID,
                    pid: d.pid.unwrap(),
                    number,
                    usage_page: page,
                    usage,
                    collection,
                };
                crate::Matcher::new(&[]).find(&i).map(|m| m.entry.driver)
            };
            // Windows: collections are apart; Linux: one node, listed by usage.
            for c in [Some(1), Some(2), None] {
                assert_eq!(part(2, 0x59, 1, c), Some(crate::hid_lamparray::DRIVER));
            }
            assert_eq!(part(0, 0x59, 1, None), Some(crate::hid_lamparray::DRIVER));
            assert_eq!(part(2, 0xFF00, 1, Some(1)), Some(DRIVER));
            assert_eq!(part(2, 0xFF00, 1, None), Some(DRIVER));
            assert_eq!(part(2, 0xFF00, 1, Some(2)), None);
            assert_eq!(part(0, 0xFF00, 1, None), None);
        }
    }

    #[test]
    fn a_device_with_other_reports_is_left_alone() {
        let desc = |n: u8| {
            vec![
                0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00,
                0x75, 0x08, 0x95, n, 0x09, 0x01, 0x81, 0x02, 0x09, 0x01, 0x91, 0x02, 0xC0,
            ]
        };
        assert!(check_descriptor(&desc(63)).is_ok());
        assert!(check_descriptor(&desc(8)).is_err());
        assert!(check_descriptor(&[]).is_err());
    }
}
