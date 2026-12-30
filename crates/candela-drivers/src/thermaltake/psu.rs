//! The iRGB Plus power supply (`264a:2329`, section 6.2): readings only. Its fan
//! mode and lighting can't be sent.

use crate::hid_util::HidIo;
use crate::laptop_usb::refused;
use crate::read_only::{Source, answer, drain, sensor};
use candela_core::{DeviceError, DeviceInfo, DeviceResult, SensorKind, SensorReading};
use std::time::Duration;

const REPORT: usize = 64;
/// How long an answer may take (section 8).
const ANSWER: Duration = Duration::from_millis(250);

/// The values by their number: key, label and kind.
pub(crate) const VALUES: [(u8, &str, &str, SensorKind); 9] = [
    (0x33, "input_voltage", "Input voltage", SensorKind::Voltage),
    (
        0x34,
        "12v_voltage",
        "12 V rail voltage",
        SensorKind::Voltage,
    ),
    (0x35, "5v_voltage", "5 V rail voltage", SensorKind::Voltage),
    (
        0x36,
        "3v3_voltage",
        "3.3 V rail voltage",
        SensorKind::Voltage,
    ),
    (
        0x37,
        "12v_current",
        "12 V rail current",
        SensorKind::Current,
    ),
    (0x38, "5v_current", "5 V rail current", SensorKind::Current),
    (
        0x39,
        "3v3_current",
        "3.3 V rail current",
        SensorKind::Current,
    ),
    (0x3A, "temperature", "Temperature", SensorKind::Temperature),
    (0x3B, "fan", "Fan", SensorKind::Fan),
];

const START: [u8; 2] = [0xFE, 0x31];

fn message(head: [u8; 2]) -> [u8; REPORT + 1] {
    let mut m = [0u8; REPORT + 1];
    m[1..3].copy_from_slice(&head);
    m
}

/// The allow-list: the start message and the reads of [`VALUES`].
pub(crate) fn allowed(report: &[u8]) -> Result<(), String> {
    let known = report == message(START)
        || VALUES
            .iter()
            .any(|&(number, ..)| report == message([0x31, number]));
    known
        .then_some(())
        .ok_or_else(|| refused(report, "not a read of this power supply"))
}

/// The 16-bit number: an 11-bit value and a power of two, whose sign counts as -16.
pub(crate) fn number(raw: u16) -> f64 {
    let mut exponent = i32::from((raw >> 11) & 0x0F);
    if raw & 0x8000 != 0 {
        exponent -= 16;
    }
    f64::from(raw & 0x07FF) * 2f64.powi(exponent)
}

pub(crate) struct Psu<I> {
    io: I,
    info: DeviceInfo,
    readings: Vec<SensorReading>,
}

impl<I: HidIo> Psu<I> {
    pub(crate) fn open(io: I, info: DeviceInfo) -> DeviceResult<Self> {
        let mut psu = Self {
            io,
            info,
            readings: Vec::new(),
        };
        psu.wake()?;
        Ok(psu)
    }

    /// One request and its answer, which repeats the request's two bytes (the start
    /// message's is only described as the model's text, so any is taken for it); the
    /// request goes out once more when none comes.
    fn ask(&mut self, head: [u8; 2]) -> DeviceResult<[u8; 2]> {
        let report = message(head);
        allowed(&report).map_err(DeviceError::Protocol)?;
        for last in [false, true] {
            drain(&mut self.io)?;
            self.io.write(&report)?;
            match answer(&mut self.io, ANSWER, |r| {
                (r.len() >= 4 && (r[..2] == head || head == START)).then(|| [r[2], r[3]])
            }) {
                Err(DeviceError::Timeout) if !last => {}
                done => return done,
            }
        }
        Err(DeviceError::Timeout)
    }
}

impl<I: HidIo> Source for Psu<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        vec![
            "Untested. Read only: Candela changes nothing on this power supply.".into(),
            super::OTHER_SOFTWARE_NOTE.into(),
        ]
    }

    /// A round every 1 to 2 s (section 7.3).
    fn every(&self) -> Duration {
        Duration::from_millis(1400)
    }

    fn stale(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn wake(&mut self) -> DeviceResult<()> {
        self.ask(START).map(|_| ())
    }

    fn read(&mut self) -> DeviceResult<()> {
        let mut out = Vec::new();
        for (which, key, label, kind) in VALUES {
            let v = number(u16::from_le_bytes(self.ask([0x31, which])?));
            out.push(sensor(&self.info, key, kind, label, v));
        }
        self.readings = out;
        Ok(())
    }

    fn sensors(&self) -> Vec<SensorReading> {
        self.readings.clone()
    }
}
