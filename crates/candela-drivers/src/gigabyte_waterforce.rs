//! Gigabyte's AORUS WATERFORCE X 240, 280 and 360 coolers: readings only.
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! description in
//! [`docs/protocols/gigabyte-waterforce.md`](../../../docs/protocols/gigabyte-waterforce.md)
//! and Candela's own code alone; section numbers in comments are that description's.
//!
//! What it drives: the coolant's temperature and the speed and duty of the pump and
//! the fans.
//!
//! The protocol in short: one question, `99 DA`, in an output report of 6144 bytes
//! every two seconds; the answer starts with the same two bytes.
//!
//! The quirks:
//!
//! - **That question is the only message.** The pump, the fans and the screen are set
//!   over the same report, nobody knows what of it is kept, and some messages upset
//!   the cooler, so [`allowed`] knows one constant message, asked right before the
//!   only write.
//! - Pictures can't be streamed to its screen, only stored in it: not driven.
//! - On Linux a cooler the kernel's driver has isn't opened at all.

use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo};
use crate::laptop_usb::{refused, report_len};
use crate::read_only::{ReadOnly, Source, answer, describe, drain, report_descriptor, sensor};
use crate::{Opened, SupportedDevice, device_nodes};
use candela_core::{
    Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, SensorKind, SensorReading,
};
use hidapi::HidApi;
use std::time::Duration;

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "gigabyte_waterforce";
const VENDOR: &str = "Gigabyte";
const VID: u16 = 0x1044;
const PID: u16 = 0x7A4D;

pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: VENDOR,
    name: "AORUS WATERFORCE X",
    vid: VID,
    pid: Some(PID),
    interface: None,
    // Not described: the report descriptor decides.
    usage_page: None,
    usage: None,
    collection: None,
    experimental: true,
}];

/// The report's id, which is also its first byte, and the question.
const ID: u8 = 0x99;
const STATUS: [u8; 2] = [ID, 0xDA];
/// The report with its id (section 3).
const REPORT: usize = 6144;
/// Section 8.
const ANSWER: Duration = Duration::from_secs(2);
/// Speeds from here on are wrong readings.
const RPM_WRONG: u16 = 10_000;

/// The one message.
fn question() -> Vec<u8> {
    let mut m = vec![0; REPORT];
    m[..2].copy_from_slice(&STATUS);
    m
}

fn allowed(m: &[u8]) -> Result<(), String> {
    (m == question())
        .then_some(())
        .ok_or_else(|| refused(m, "not the question for the status"))
}

/// Section 10.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Status {
    fan: u16,
    pump: u16,
    fan_duty: u8,
    pump_duty: u8,
    /// °C; `None` when it can't be true.
    coolant: Option<u8>,
}

/// `None`: not an answer to [`question`], or one that makes no sense.
fn status(r: &[u8]) -> Option<Status> {
    let s = r.get(..14).filter(|r| r[..2] == STATUS)?;
    let word = |at: usize| u16::from_le_bytes([s[at], s[at + 1]]);
    let read = Status {
        fan: word(2),
        pump: word(5),
        fan_duty: s[8],
        pump_duty: s[9],
        coolant: (1..=100).contains(&s[13]).then_some(s[13]),
    };
    let sane = read.fan < RPM_WRONG
        && read.pump < RPM_WRONG
        && read.fan_duty <= 100
        && read.pump_duty <= 100;
    sane.then_some(read)
}

struct Cooler<I> {
    io: I,
    info: DeviceInfo,
    status: Option<Status>,
}

impl<I: HidIo> Cooler<I> {
    fn open(io: I, info: DeviceInfo) -> DeviceResult<Self> {
        let mut c = Self {
            io,
            info,
            status: None,
        };
        c.read()?;
        Ok(c)
    }
}

impl<I: HidIo> Source for Cooler<I> {
    fn facts(&self) -> candela_core::Facts {
        // Every one of them reads its coolant's temperature.
        candela_core::Facts { coolant: true, ..Default::default() }
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        vec![
            "Untested. Candela only reads this cooler; set it up in Gigabyte Control Center."
                .into(),
        ]
    }

    /// Every two seconds at most, as the service asks once a second.
    fn every(&self) -> Duration {
        Duration::from_secs(2)
    }

    fn stale(&self) -> Duration {
        Duration::from_secs(7)
    }

    fn read(&mut self) -> DeviceResult<()> {
        drain(&mut self.io)?;
        let m = question();
        allowed(&m).map_err(DeviceError::Protocol)?;
        self.io.write(&m)?;
        self.status = Some(answer(&mut self.io, ANSWER, status)?);
        Ok(())
    }

    fn sensors(&self) -> Vec<SensorReading> {
        use SensorKind::{Fan, Load, Temperature};
        let Some(s) = self.status else {
            return Vec::new();
        };
        let of = |key, kind, label, v| sensor(&self.info, key, kind, label, v);
        let coolant = s
            .coolant
            .map(|t| of("liquid", Temperature, "Liquid temperature", f64::from(t)));
        coolant
            .into_iter()
            .chain([
                of("pump", Fan, "Pump", f64::from(s.pump)),
                of("pump_duty", Load, "Pump duty", f64::from(s.pump_duty)),
                of("fan", Fan, "Fans", f64::from(s.fan)),
                of("fan_duty", Load, "Fans duty", f64::from(s.fan_duty)),
            ])
            .collect()
    }
}

/// Opens the interface with the cooler's report, once it answers.
pub fn open(api: &HidApi, found: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_device(api, found, entry), Vec::new())
}

fn open_device(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    if (found.vendor_id(), found.product_id()) != (VID, PID) {
        return Err(format!("{DRIVER}: opens each id only as itself"));
    }
    if let Some(why) = device_nodes::kernel_has_it(&found.path().to_string_lossy()) {
        return Err(why);
    }
    let io = hid_util::open_device(api, found)?;
    check_descriptor(&report_descriptor(&io)?)?;
    let id = hid_util::device_id(DRIVER, found);
    let info = describe(found, id, (VENDOR, entry.name), DeviceKind::Cooler, DRIVER);
    let cooler = Cooler::open(io, info).map_err(|e| format!("{VENDOR} {}: {e}", entry.name))?;
    Ok(Box::new(ReadOnly::new(cooler)))
}

/// Output report 99 of 6144 bytes, and an input report 99 (section 3).
fn check_descriptor(desc: &[u8]) -> Result<(), String> {
    let [out, answers] = [Kind::Output, Kind::Input].map(|k| report_len(desc, k, ID));
    if out == Some(REPORT) && answers.is_some_and(|n| n >= 14) {
        return Ok(());
    }
    Err(format!(
        "its reports ({out:?}, {answers:?}) aren't a WATERFORCE X's; Candela sends nothing to it"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{Answering, packet, test_info, value};

    const GOLDEN: &str = "99 DA 78 05 00 F0 0A 00 32 46 00 00 00 1F";

    #[test]
    fn a_cooler_is_read_with_the_golden_packets() {
        let io = Answering {
            mock: MockIo::new(),
            // Another program's answer comes first.
            rule: |_: &[u8]| vec![packet("99 E0", 256), packet(GOLDEN, 256)],
        };
        let mut d = ReadOnly::new(Cooler::open(io, test_info(DRIVER)).unwrap());
        d.start().unwrap();
        let s = d.sensor_readings();
        for (key, v) in [
            ("fan", 1400.0),
            ("pump", 2800.0),
            ("fan_duty", 50.0),
            ("pump_duty", 70.0),
            ("liquid", 31.0),
        ] {
            assert_eq!(value(&s, key), Some(v), "{key}");
        }
        // Not asked again within two seconds, and nothing at the stop.
        d.keepalive().unwrap();
        d.stop().unwrap();
        assert!(d.fan_channels().is_empty());
        let asked = packet("99 DA", 6144);
        assert_eq!(d.source.io.mock.writes(), [asked.clone(), asked]);
    }

    #[test]
    fn a_silent_cooler_is_not_opened() {
        let io = Answering {
            mock: MockIo::new(),
            rule: |_: &[u8]| vec![packet("99 E0", 256)],
        };
        let c = Cooler::open(io, test_info(DRIVER));
        assert!(matches!(c, Err(DeviceError::Timeout)));
    }

    #[test]
    fn answers_that_make_no_sense_are_skipped() {
        let ok = packet(GOLDEN, 256);
        for (at, wrong) in [(0, 0), (1, 0xE0), (3, 0xFF), (6, 0xFF), (8, 101), (9, 101)] {
            let mut r = ok.clone();
            r[at] = wrong;
            assert_eq!(status(&r), None, "{at}");
        }
        assert_eq!(status(&ok[..13]), None);
        for t in [0, 101] {
            let mut r = ok.clone();
            r[13] = t;
            assert_eq!(status(&r).unwrap().coolant, None);
        }
    }

    #[test]
    fn no_other_message_can_leave() {
        assert!(allowed(&question()).is_ok());
        for at in 0..REPORT {
            let mut m = question();
            m[at] ^= 1;
            assert!(allowed(&m).is_err(), "{at}");
        }
        for command in (0..=255u8).filter(|&c| c != 0xDA) {
            assert!(allowed(&packet(&format!("99 {command:02X}"), REPORT)).is_err());
        }
        assert!(allowed(&question()[..REPORT - 1]).is_err());
        assert!(allowed(&[]).is_err());
    }

    #[test]
    fn a_device_with_other_reports_is_left_alone() {
        use crate::laptop_usb::tests::descriptor;
        let both = |out, answers| {
            let mut d = descriptor(Kind::Output, Some(ID), out);
            d.extend(descriptor(Kind::Input, Some(ID), answers));
            d
        };
        assert!(check_descriptor(&both(6143, 255)).is_ok());
        assert!(check_descriptor(&both(63, 255)).is_err());
        assert!(check_descriptor(&descriptor(Kind::Output, Some(ID), 6143)).is_err());
        assert!(check_descriptor(&[]).is_err());
    }
}
