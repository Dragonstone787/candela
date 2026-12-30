//! NZXT's E500, E650 and E850 power supplies (made by Seasonic, with a USB link):
//! readings only.
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! description in [`docs/protocols/nzxt-e-psu.md`](../../../docs/protocols/nzxt-e-psu.md)
//! and Candela's own code alone; section numbers in comments are that description's.
//!
//! What it drives: the temperature, the fan's speed, and each of the five output
//! rails' voltage, current and power, once a second, as sensors; the firmware version
//! once, when it opens.
//!
//! The protocol in short: a small USB bridge passes SMBus reads on to the power
//! supply's monitoring chip. A request is one 64-byte report without a report id:
//! `AD`, the sizes of the read, the chip's address `60` and the command, for a rail
//! after the PMBus page-plus-read `06 02` and the rail's number. The answer, `AA`,
//! carries the value, low byte first, then the SMBus checksum of the read.
//!
//! The quirks:
//!
//! - **Nothing is set.** [`allowed`], asked right before the only write, knows the 23
//!   reads of section 6, byte for byte, and nothing else: no fan command, nothing about
//!   faults or limits, none of NZXT CAM's own messages.
//! - **The checksum** after the value is checked on every answer ([`pec`]). An answer
//!   that fails it or another check of section 5 is dropped and the request sent again,
//!   three times in all. As the checksum covers the command and the rail, an answer to
//!   another request fails it too.
//! - **NZXT CAM:** two programs that read the power supply get each other's answers
//!   (section 12). While NZXT's program runs, or CoolerControl, which the service counts
//!   as one of NZXT's on Linux ([`crate::on_makers_program`]), Candela sends nothing and
//!   shows no readings. Nor before the service has read which programs run: right
//!   after the start, one may.
//! - Values that can't be true (a negative current, a 12 V rail at 40 V) are dropped:
//!   some units' chip gives wrong ones (section 5).
//! - The vendor id is `7793`, NZXT's 1E71 written in decimal (section 2). Only these
//!   three ids are opened.
//! - A rail's voltage takes two reads: its output mode gives the exponent.

use crate::corsair_psu::protocol::linear11;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo};
use crate::laptop_usb::{refused, report_len};
use crate::read_only::{
    MakersApp, ReadOnly, Source, answer, describe, drain, makers_program, report_descriptor,
    sensor,
};
use crate::{Opened, SupportedDevice, device_nodes};
use candela_core::{
    Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, SensorKind, SensorReading,
};
use hidapi::HidApi;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "nzxt_e_psu";
const VENDOR: &str = "NZXT";
/// Not NZXT's own vendor id (section 2).
const VID: u16 = 0x7793;

/// A report without an id, and as written: the id 0 in front (section 3).
const REPORT: usize = 64;
const WRITTEN: usize = REPORT + 1;
/// Section 8: the source gives none; the reader's choice.
const ANSWER: Duration = Duration::from_millis(500);
/// Section 8: since the last answer, before each request.
const PAUSE: Duration = Duration::from_micros(2500);
/// Section 5: tries per reading.
const TRIES: usize = 3;

/// Byte 0 of a request and of an answer.
const REQUEST: u8 = 0xAD;
const REPLY: u8 = 0xAA;
/// The monitoring chip's SMBus address, seven bits.
const CHIP: u8 = 0x60;
/// The PMBus page-plus-read, and the bytes that follow it.
const PAGE_READ: u8 = 0x06;
const PAGE_READ_LEN: u8 = 0x02;

/// The commands of section 6.
const TEMPERATURE: u8 = 0x8E;
const FAN: u8 = 0x90;
const FIRMWARE: u8 = 0xFC;
const OUTPUT_MODE: u8 = 0x20;
const VOLTAGE: u8 = 0x8B;
const CURRENT: u8 = 0x8C;
const POWER: u8 = 0x96;

/// The rails, pages 0 to 4: their key, the name section 6 gives them and their
/// voltage. The description calls those names not certain; the doubt is in
/// docs/guide/device-notes.md, not on the page.
const RAILS: [(&str, &str, f64); 5] = [
    ("rail0", "+12 V peripherals", 12.0),
    ("rail1", "+12 V EPS and ATX12V", 12.0),
    ("rail2", "+12 V motherboard and PCIe", 12.0),
    ("rail3", "+5 V", 5.0),
    ("rail4", "+3.3 V", 3.3),
];

const NOTE: &str = "Untested. Candela only reads the power supply, and leaves it alone while NZXT \
     CAM or CoolerControl runs.";

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        // Its only HID interface; the sources don't give its usage page (section 2).
        interface: None,
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Section 2: one protocol for the three.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x5911, "E500"),
    entry(0x5912, "E650"),
    entry(0x2500, "E850"),
];

/// One read of section 6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    /// `len` bytes of `command`.
    Plain { command: u8, len: u8 },
    /// `len` bytes of `command` of rail (page) `rail`.
    Rail { rail: u8, command: u8, len: u8 },
}

impl Ask {
    const fn plain(command: u8) -> Self {
        Ask::Plain { command, len: 2 }
    }

    const fn rail(rail: u8, command: u8) -> Self {
        let len = if command == OUTPUT_MODE { 1 } else { 2 };
        Ask::Rail { rail, command, len }
    }

    /// The request as written (section 4).
    fn message(self) -> [u8; WRITTEN] {
        let mut m = [0; WRITTEN];
        match self {
            Ask::Plain { command, len } => {
                m[1..7].copy_from_slice(&[REQUEST, 0, len + 1, 1, CHIP, command]);
            }
            Ask::Rail { rail, command, len } => m[1..10].copy_from_slice(&[
                REQUEST,
                0,
                len + 2,
                4,
                CHIP,
                PAGE_READ,
                PAGE_READ_LEN,
                rail,
                command,
            ]),
        }
        m
    }

    /// The value of an answer to this request, if it is one: the checks of section 5,
    /// the checksum among them.
    fn value(self, r: &[u8]) -> Option<Vec<u8>> {
        let (address, read) = (CHIP << 1, CHIP << 1 | 1);
        let (len, at, mut covered) = match self {
            Ask::Plain { command, len } => (len, 2, vec![address, command, read]),
            Ask::Rail { rail, command, len } => {
                if r.get(2) != Some(&len) {
                    return None;
                }
                let covered = vec![address, PAGE_READ, PAGE_READ_LEN, rail, command, read, len];
                (len, 3, covered)
            }
        };
        if r.first() != Some(&REPLY) || r.get(1) != Some(&self.message()[3]) {
            return None;
        }
        let value = r.get(at..at + usize::from(len))?;
        covered.extend_from_slice(value);
        (r.get(at + usize::from(len)) == Some(&pec(&covered))).then(|| value.to_vec())
    }
}

/// Every request this driver sends: the reads of section 6, of the rails 0 to 4.
fn asks() -> [Ask; 3 + 4 * RAILS.len()] {
    const PER_RAIL: [u8; 4] = [OUTPUT_MODE, VOLTAGE, CURRENT, POWER];
    let mut out = [Ask::plain(TEMPERATURE); 3 + 4 * RAILS.len()];
    (out[1], out[2]) = (Ask::plain(FAN), Ask::plain(FIRMWARE));
    for (i, ask) in out[3..].iter_mut().enumerate() {
        *ask = Ask::rail((i / 4) as u8, PER_RAIL[i % 4]);
    }
    out
}

/// The allow-list: whole messages.
fn allowed(m: &[u8]) -> Result<(), String> {
    asks()
        .iter()
        .any(|a| m == a.message())
        .then_some(())
        .ok_or_else(|| refused(m, "not one of the reads of section 6"))
}

/// The SMBus packet error code: CRC-8 with the polynomial 07, from 00, nothing
/// reflected or added at the end (section 5).
fn pec(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |crc, &b| {
        (0..8).fold(crc ^ b, |c, _| if c & 0x80 != 0 { c << 1 ^ 0x07 } else { c << 1 })
    })
}

/// A rail's volts from its output mode and its voltage word (section 4); `None`
/// when the mode isn't the linear one.
fn volts(mode: u8, word: [u8; 2]) -> Option<f64> {
    if mode >> 5 != 0 {
        return None;
    }
    // The low five bits, with their sign.
    let exponent = (mode << 3) as i8 >> 3;
    Some(f64::from(u16::from_le_bytes(word)) * 2f64.powi(i32::from(exponent)))
}

/// The firmware version from its two bytes, minor then major (section 6): "A018".
/// `None` when the major isn't a letter.
fn firmware([minor, major]: [u8; 2]) -> Option<String> {
    major
        .is_ascii_alphabetic()
        .then(|| format!("{}{minor:03}", char::from(major)))
}

/// Whether a reading can be true: some units' chip gives wrong values (section 5).
/// `rated`: the rail's voltage.
fn plausible(kind: SensorKind, rated: f64, v: f64) -> bool {
    match kind {
        SensorKind::Voltage => (0.75 * rated..=1.25 * rated).contains(&v),
        SensorKind::Current => (0.0..=100.0).contains(&v),
        SensorKind::Power => (0.0..=1500.0).contains(&v),
        SensorKind::Temperature => (0.0..=150.0).contains(&v),
        SensorKind::Fan => (0.0..=10_000.0).contains(&v),
        _ => false,
    }
}

/// One reading: its key, kind, label and value.
type Reading = (String, SensorKind, &'static str, f64);

/// Whether one of NZXT's programs runs now.
type Running = Box<dyn Fn() -> MakersApp + Send>;

struct Supply<I> {
    io: I,
    info: DeviceInfo,
    running: Running,
    /// The program that has the power supply now: nothing goes out meanwhile.
    left_to: Option<&'static str>,
    /// It answered the firmware read as one of these power supplies does.
    known: bool,
    /// When the last request was answered or given up.
    last: Option<Instant>,
    values: Vec<Reading>,
}

impl<I: HidIo> Supply<I> {
    /// Only the firmware is asked for here, and only while no other program may read
    /// the power supply; the rounds are the worker's.
    fn open(io: I, info: DeviceInfo, running: Running) -> DeviceResult<Self> {
        let mut s = Self {
            io,
            info,
            running,
            left_to: None,
            known: false,
            last: None,
            values: Vec::new(),
        };
        if (s.running)() == MakersApp::NoneRuns {
            s.identify()?;
        }
        Ok(s)
    }

    /// Sends a request and takes its answer, three tries at most (section 5). `None`:
    /// only bad answers; [`DeviceError::Timeout`]: none at all.
    fn ask(&mut self, ask: Ask) -> DeviceResult<Option<Vec<u8>>> {
        let m = ask.message();
        let mut answered = false;
        for _ in 0..TRIES {
            if let Some(at) = self.last {
                std::thread::sleep(PAUSE.saturating_sub(at.elapsed()));
            }
            drain(&mut self.io)?;
            allowed(&m).map_err(DeviceError::Protocol)?;
            self.io.write(&m)?;
            let got = answer(&mut self.io, ANSWER, |r| Some(ask.value(r)));
            self.last = Some(Instant::now());
            match got {
                Ok(Some(value)) => return Ok(Some(value)),
                Ok(None) => answered = true,
                Err(DeviceError::Timeout) => {}
                Err(e) => return Err(e),
            }
        }
        if answered {
            tracing::debug!("{}: no good answer to {ask:?}", self.info.name);
            Ok(None)
        } else {
            Err(DeviceError::Timeout)
        }
    }

    /// The firmware version: the harmless question that tells it is one of these
    /// power supplies before anything else goes out.
    fn identify(&mut self) -> DeviceResult<()> {
        let version = self
            .ask(Ask::plain(FIRMWARE))?
            .and_then(|v| firmware([v[0], v[1]]))
            .ok_or_else(|| {
                DeviceError::Unsupported(
                    "it doesn't answer as an NZXT E-series power supply does; Candela sends it \
                     nothing more"
                        .into(),
                )
            })?;
        self.info.firmware = Some(version);
        self.known = true;
        Ok(())
    }

    /// One round of section 7. Readings it didn't get are left out; one request
    /// without any answer ends it.
    fn round(&mut self) -> DeviceResult<()> {
        if !self.known {
            self.identify()?;
        }
        let mut values = Vec::new();
        let mut keep = |key: String, kind, label, rated, v: f64| {
            if plausible(kind, rated, v) {
                values.push((key, kind, label, v));
            }
        };
        for (command, key, kind, label) in [
            (TEMPERATURE, "temperature", SensorKind::Temperature, "Temperature"),
            (FAN, "fan", SensorKind::Fan, "Fan"),
        ] {
            if let Some(v) = self.ask(Ask::plain(command))? {
                keep(key.into(), kind, label, 0.0, linear11(v[0], v[1]));
            }
        }
        for (rail, (key, label, rated)) in (0..).zip(RAILS) {
            // The voltage word is no use without the exponent: not asked for then.
            let mode = self.ask(Ask::rail(rail, OUTPUT_MODE))?;
            if let Some(mode) = mode.filter(|m| m[0] >> 5 == 0)
                && let Some(word) = self.ask(Ask::rail(rail, VOLTAGE))?
                && let Some(v) = volts(mode[0], [word[0], word[1]])
            {
                keep(format!("{key}_volts"), SensorKind::Voltage, label, rated, v);
            }
            for (command, unit, kind) in [
                (CURRENT, "amps", SensorKind::Current),
                (POWER, "watts", SensorKind::Power),
            ] {
                if let Some(v) = self.ask(Ask::rail(rail, command))? {
                    keep(format!("{key}_{unit}"), kind, label, rated, linear11(v[0], v[1]));
                }
            }
        }
        self.values = values;
        Ok(())
    }
}

impl<I: HidIo> Source for Supply<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        vec![NOTE.into()]
    }

    /// Section 7: once a second at most.
    fn every(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn read(&mut self) -> DeviceResult<()> {
        let now = (self.running)();
        self.left_to = match now {
            MakersApp::Runs(app) => Some(app),
            MakersApp::NotKnown | MakersApp::NoneRuns => None,
        };
        if now != MakersApp::NoneRuns {
            // Section 12: its answers and Candela's would mix. While the service
            // doesn't know yet, the round waits without a word.
            self.values.clear();
            return Ok(());
        }
        self.round()
    }

    fn sensors(&self) -> Vec<SensorReading> {
        self.values
            .iter()
            .map(|(key, kind, label, v)| sensor(&self.info, key, *kind, *label, *v))
            .collect()
    }

    fn warning(&self) -> Option<String> {
        self.left_to.map(|app| {
            format!("{app} is running, so Candela leaves the power supply to it until it is closed.")
        })
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.values.clear();
        self.left_to = None;
        Ok(())
    }
}

/// Opens a power supply whose reports fit and that answers as one of these does.
pub fn open(api: &HidApi, found: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_device(api, found, entry), Vec::new())
}

fn open_device(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    own_ids(found.vendor_id(), found.product_id(), entry)?;
    if let Some(why) = device_nodes::kernel_has_it(&found.path().to_string_lossy()) {
        return Err(why);
    }
    let io = hid_util::open_device(api, found)?;
    check_descriptor(&report_descriptor(&io)?)?;
    let id = hid_util::device_id(DRIVER, found);
    let info = describe(
        found,
        id,
        (VENDOR, entry.name),
        DeviceKind::PowerSupply,
        DRIVER,
    );
    // NZXT CAM's process names aren't known for sure (question 4): the service's list
    // of other programs guesses them from the program's name.
    let running: Running = Box::new(|| makers_program(VENDOR));
    let supply = Supply::open(io, info, running)
        .map_err(|e| format!("{VENDOR} {}: {e}", entry.name))?;
    Ok(Box::new(ReadOnly::new(supply)))
}

/// Only the three ids of [`SUPPORTED`], each as its own entry: not what a device rule
/// gives this driver.
fn own_ids(vid: u16, pid: u16, entry: &SupportedDevice) -> Result<(), String> {
    let ours = SUPPORTED.iter().any(|e| e.pid == Some(pid));
    let as_itself = entry.driver == DRIVER && entry.vid == VID && entry.pid == Some(pid);
    if vid != VID || !ours || !as_itself {
        return Err(format!("{DRIVER}: opens each id only as itself"));
    }
    Ok(())
}

/// 64 bytes both ways without a report id (section 3).
fn check_descriptor(desc: &[u8]) -> Result<(), String> {
    let lens = [Kind::Output, Kind::Input].map(|k| report_len(desc, k, 0));
    if lens != [Some(WRITTEN); 2] {
        return Err(format!(
            "its reports ({lens:?}) aren't an NZXT E-series power supply's; Candela sends \
             nothing to it"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{Answering, packet, test_info, value, written};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    /// Section 13, the requests and the answers captured on an E850.
    const G1: (&str, &str) = ("AD 00 03 01 60 FC", "AA 03 12 41 EF");
    const G2: (&str, &str) = ("AD 00 03 01 60 8E", "AA 03 39 00 08");
    const G3: (&str, &str) = ("AD 00 03 01 60 90", "AA 03 00 00 EF");
    const G4: (&str, &str) = ("AD 00 03 04 60 06 02 00 20", "AA 03 01 19 8F");
    const G5: (&str, &str) = ("AD 00 04 04 60 06 02 00 8B", "AA 04 02 12 06 D0");
    const G6: (&str, &str) = ("AD 00 04 04 60 06 02 00 8C", "AA 04 02 98 C9 AE");
    const G7: (&str, &str) = ("AD 00 04 04 60 06 02 00 96", "AA 04 02 6B E2 BB");
    const G8: &str = "AD 00 04 04 60 06 02 04 8B";
    const G9: &str = "AA 03 39 00 09";

    /// The answer a power supply gives to `m`: the captured one where there is one, and
    /// for the other rails rail 0's, its checksum made for that rail.
    fn e850(m: &[u8]) -> Vec<Vec<u8>> {
        let ask = asks().into_iter().find(|a| a.message() == m);
        let Some(ask) = ask else {
            panic!("not a read: {m:02X?}");
        };
        let rail_0 = match ask {
            Ask::Rail { command, .. } => Ask::rail(0, command),
            plain => plain,
        };
        let (_, reply) = [G1, G2, G3, G4, G5, G6, G7]
            .into_iter()
            .find(|(r, _)| written(r, 64) == rail_0.message())
            .unwrap();
        let mut r = packet(reply, 64);
        let n = usize::from(r[1]) - 1;
        if let Ask::Rail { rail, command, len } = ask {
            let mut covered = vec![0xC0, 0x06, 0x02, rail, command, 0xC1, len];
            covered.extend_from_slice(&r[3..2 + n]);
            r[2 + n] = pec(&covered);
        }
        vec![r]
    }

    fn supply<F: FnMut(&[u8]) -> Vec<Vec<u8>> + Send>(
        rule: F,
        running: Running,
    ) -> DeviceResult<Supply<Answering<F>>> {
        let io = Answering {
            mock: MockIo::new(),
            rule,
        };
        Supply::open(io, test_info(DRIVER), running)
    }

    fn nothing() -> Running {
        Box::new(|| MakersApp::NoneRuns)
    }

    /// Every request of a round, in order, as written.
    fn round() -> Vec<Vec<u8>> {
        let mut out = vec![written(G2.0, 64), written(G3.0, 64)];
        for rail in 0..5 {
            for command in [OUTPUT_MODE, VOLTAGE, CURRENT, POWER] {
                out.push(Ask::rail(rail, command).message().to_vec());
            }
        }
        out
    }

    #[test]
    fn the_checksum_is_the_one_of_every_captured_answer() {
        assert_eq!(pec(&[0xC0, 0xFC, 0xC1, 0x12, 0x41]), 0xEF);
        assert_eq!(pec(&[0xC0, 0x8E, 0xC1, 0x39, 0x00]), 0x08);
        assert_eq!(pec(&[0xC0, 0x90, 0xC1, 0x00, 0x00]), 0xEF);
        let rail = |c, n, v: &[u8]| {
            let mut b = vec![0xC0, 0x06, 0x02, 0x00, c, 0xC1, n];
            b.extend_from_slice(v);
            pec(&b)
        };
        assert_eq!(rail(0x20, 1, &[0x19]), 0x8F);
        assert_eq!(rail(0x8B, 2, &[0x12, 0x06]), 0xD0);
        assert_eq!(rail(0x8C, 2, &[0x98, 0xC9]), 0xAE);
        assert_eq!(rail(0x96, 2, &[0x6B, 0xE2]), 0xBB);
    }

    #[test]
    fn requests_and_answers_are_the_golden_packets() {
        for ((request, reply), ask, want) in [
            (G1, Ask::plain(FIRMWARE), vec![0x12, 0x41]),
            (G2, Ask::plain(TEMPERATURE), vec![0x39, 0x00]),
            (G3, Ask::plain(FAN), vec![0x00, 0x00]),
            (G4, Ask::rail(0, OUTPUT_MODE), vec![0x19]),
            (G5, Ask::rail(0, VOLTAGE), vec![0x12, 0x06]),
            (G6, Ask::rail(0, CURRENT), vec![0x98, 0xC9]),
            (G7, Ask::rail(0, POWER), vec![0x6B, 0xE2]),
        ] {
            assert_eq!(ask.message().to_vec(), written(request, 64), "{request}");
            assert_eq!(ask.value(&packet(reply, 64)), Some(want), "{reply}");
        }
        assert_eq!(Ask::rail(4, VOLTAGE).message().to_vec(), written(G8, 64));
        assert_eq!(asks().len(), 23);
    }

    #[test]
    fn the_values_are_those_of_section_13() {
        assert_eq!(firmware([0x12, 0x41]).as_deref(), Some("A018"));
        assert_eq!(firmware([0x12, 0x00]), None);
        assert_eq!(linear11(0x39, 0x00), 57.0);
        assert_eq!(linear11(0x00, 0x00), 0.0);
        assert_eq!(volts(0x19, [0x12, 0x06]), Some(12.140625));
        // Not the linear mode: no voltage.
        assert_eq!(volts(0x39, [0x12, 0x06]), None);
        assert_eq!(linear11(0x98, 0xC9), 3.1875);
        assert_eq!(linear11(0x6B, 0xE2), 38.6875);
    }

    #[test]
    fn a_bad_answer_is_refused() {
        let temperature = Ask::plain(TEMPERATURE);
        assert_eq!(temperature.value(&packet(G9, 64)), None, "G9's checksum");
        for bad in [
            "AB 03 39 00 08", // marker
            "AA 04 39 00 08", // length
            "AA 03 39 01 08", // value
            "AA 03 12 41 EF", // the firmware's answer: another command
        ] {
            assert_eq!(temperature.value(&packet(bad, 64)), None, "{bad}");
        }
        assert_eq!(temperature.value(&[0xAA, 0x03, 0x39]), None, "too short");
        let rail = Ask::rail(0, VOLTAGE);
        for bad in [
            "AA 04 FF 12 06 D0", // the count of a chip that is busy (question 3)
            "AA 04 01 12 06 D0",
            "AA 04 02 12 06 D1",
        ] {
            assert_eq!(rail.value(&packet(bad, 64)), None, "{bad}");
        }
        // Rail 0's answer for rail 1: the checksum covers the rail.
        assert_eq!(Ask::rail(1, VOLTAGE).value(&packet(G5.1, 64)), None);
    }

    #[test]
    fn a_round_reads_everything_with_the_golden_packets() {
        let mut s = supply(e850, nothing()).unwrap();
        assert_eq!(s.info.firmware.as_deref(), Some("A018"));
        s.read().unwrap();
        let mut want = vec![written(G1.0, 64)];
        want.extend(round());
        assert_eq!(s.io.mock.writes(), want);
        let r = s.sensors();
        for (key, v) in [
            ("temperature", 57.0),
            ("fan", 0.0),
            ("rail0_volts", 12.140625),
            ("rail0_amps", 3.1875),
            ("rail0_watts", 38.6875),
            ("rail4_amps", 3.1875),
        ] {
            assert_eq!(value(&r, key), Some(v), "{key}");
        }
        // 12.14 V is no 5 V nor 3.3 V rail's voltage: dropped.
        assert_eq!(value(&r, "rail2_volts"), Some(12.140625));
        assert_eq!(value(&r, "rail3_volts"), None);
        assert_eq!(value(&r, "rail4_volts"), None);
        assert_eq!(r.len(), 2 + 3 * 3 + 2 * 2);
        let label = |key: &str| r.iter().find(|s| s.id.ends_with(key)).unwrap().label.clone();
        assert_eq!(label("/rail1_watts"), "+12 V EPS and ATX12V");
        assert_eq!(label("/rail3_amps"), "+5 V");
    }

    #[test]
    fn readings_that_cannot_be_true_are_dropped() {
        // A negative current, and 40 V on a 12 V rail.
        assert!(!plausible(SensorKind::Current, 12.0, -1.0));
        assert!(!plausible(SensorKind::Voltage, 12.0, 40.0));
        assert!(plausible(SensorKind::Voltage, 3.3, 3.31));
        assert!(!plausible(SensorKind::Temperature, 0.0, 400.0));
        assert!(!plausible(SensorKind::Power, 12.0, f64::NAN));
        let mut s = supply(
            |m| {
                let mut r = e850(m);
                // Temperature: mantissa -1 (word 07FF): -1 °C.
                if m[6] == TEMPERATURE {
                    r[0][2..5].copy_from_slice(&[0xFF, 0x07, pec(&[0xC0, 0x8E, 0xC1, 0xFF, 0x07])]);
                }
                r
            },
            nothing(),
        )
        .unwrap();
        s.read().unwrap();
        assert_eq!(value(&s.sensors(), "temperature"), None);
        assert_eq!(value(&s.sensors(), "fan"), Some(0.0));
    }

    #[test]
    fn a_bad_answer_is_asked_for_twice_more_then_skipped() {
        let mut s = supply(
            |m| {
                if m[6] == TEMPERATURE {
                    return vec![packet(G9, 64)];
                }
                e850(m)
            },
            nothing(),
        )
        .unwrap();
        s.read().unwrap();
        assert_eq!(value(&s.sensors(), "temperature"), None);
        assert_eq!(value(&s.sensors(), "fan"), Some(0.0));
        let temperature = written(G2.0, 64);
        let writes = s.io.mock.writes();
        assert_eq!(writes.iter().filter(|w| **w == temperature).count(), 3);
        // The second try gets the right answer: it counts.
        let mut first = true;
        let mut s = supply(
            |m| {
                if m[6] == TEMPERATURE && std::mem::take(&mut first) {
                    return vec![packet(G9, 64)];
                }
                e850(m)
            },
            nothing(),
        )
        .unwrap();
        s.read().unwrap();
        assert_eq!(value(&s.sensors(), "temperature"), Some(57.0));
    }

    #[test]
    fn a_silent_power_supply_ends_the_round_at_once() {
        let open = supply(|_| Vec::new(), nothing());
        assert!(matches!(open, Err(DeviceError::Timeout)));
        let silent = Arc::new(AtomicBool::new(false));
        let quiet = Arc::clone(&silent);
        let rule = move |m: &[u8]| if quiet.load(Ordering::SeqCst) { Vec::new() } else { e850(m) };
        let mut s = supply(rule, nothing()).unwrap();
        s.read().unwrap();
        s.io.mock.clear();
        silent.store(true, Ordering::SeqCst);
        let before = s.sensors();
        assert!(matches!(s.read(), Err(DeviceError::Timeout)));
        // Three tries of the first request, nothing after it; the readings stay until
        // they go stale.
        assert_eq!(s.io.mock.writes(), vec![written(G2.0, 64); 3]);
        assert_eq!(s.sensors(), before);
    }

    #[test]
    fn a_device_that_answers_otherwise_gets_nothing_more() {
        // A firmware answer whose major isn't a letter.
        let s = supply(
            |m| {
                let mut r = e850(m);
                if m[6] == FIRMWARE {
                    r[0][2..5].copy_from_slice(&[0x12, 0x07, pec(&[0xC0, 0xFC, 0xC1, 0x12, 0x07])]);
                }
                r
            },
            nothing(),
        );
        assert!(matches!(s, Err(DeviceError::Unsupported(_))));
        // Only bad answers to it: asked three times, then nothing more.
        let io = Answering {
            mock: MockIo::new(),
            rule: |_: &[u8]| vec![packet(G9, 64)],
        };
        let mock = io.mock.clone();
        let s = Supply::open(io, test_info(DRIVER), nothing());
        assert!(matches!(s, Err(DeviceError::Unsupported(_))));
        assert_eq!(mock.writes(), vec![written(G1.0, 64); 3]);
    }

    /// Section 7: the firmware at the opening, then the worker's rounds, one a second.
    #[test]
    fn opening_asks_only_the_firmware_and_a_round_comes_once_a_second() {
        let s = supply(e850, nothing()).unwrap();
        assert_eq!(s.io.mock.writes(), vec![written(G1.0, 64)]);
        assert_eq!(s.every(), Duration::from_secs(1));
        let mut d = ReadOnly::new(s);
        d.start().unwrap();
        d.keepalive().unwrap();
        let mut want = vec![written(G1.0, 64)];
        want.extend(round());
        assert_eq!(d.source.io.mock.writes(), want, "one round");
    }

    #[test]
    fn nothing_goes_out_before_the_programs_are_known_nor_while_nzxt_cam_runs() {
        let app = Arc::new(Mutex::new(MakersApp::NotKnown));
        let now = Arc::clone(&app);
        let running: Running = Box::new(move || *now.lock().unwrap());
        let set = |a| *app.lock().unwrap() = a;
        // Right after the start the service hasn't read the running programs: not even
        // the firmware goes out, and nothing is said about it.
        let s = supply(e850, running).unwrap();
        let mut d = ReadOnly::new(s);
        d.start().unwrap();
        assert!(d.source.io.mock.writes().is_empty());
        assert!(d.sensor_readings().is_empty());
        assert_eq!(d.warning(), None);
        assert_eq!(d.info().firmware, None);
        // They are read, without NZXT CAM: the firmware first, then the round.
        set(MakersApp::NoneRuns);
        d.stop().unwrap();
        d.start().unwrap();
        assert_eq!(d.warning(), None);
        assert_eq!(d.info().firmware.as_deref(), Some("A018"));
        let mut want = vec![written(G1.0, 64)];
        want.extend(round());
        assert_eq!(d.source.io.mock.writes(), want);
        assert_eq!(value(&d.sensor_readings(), "temperature"), Some(57.0));
        // NZXT CAM starts: no more requests, and the readings are gone.
        set(MakersApp::Runs("NZXT CAM"));
        d.source.io.mock.clear();
        d.stop().unwrap();
        d.start().unwrap();
        assert!(d.source.io.mock.writes().is_empty());
        assert!(d.sensor_readings().is_empty());
        assert!(d.warning().unwrap().starts_with("NZXT CAM is running"));
        // Not known again: still nothing.
        set(MakersApp::NotKnown);
        d.stop().unwrap();
        d.start().unwrap();
        assert!(d.source.io.mock.writes().is_empty());
        assert_eq!(d.warning(), None);
        // Stopping sends nothing either.
        set(MakersApp::NoneRuns);
        d.stop().unwrap();
        assert!(d.source.io.mock.writes().is_empty());
        // Opened while NZXT CAM runs: nothing goes out.
        let s = supply(e850, Box::new(|| MakersApp::Runs("NZXT CAM"))).unwrap();
        assert!(s.io.mock.writes().is_empty());
    }

    /// Every write of every kind section 11 forbids, and everything else but the 23
    /// reads.
    #[test]
    fn only_the_reads_can_go_out() {
        let good: Vec<[u8; WRITTEN]> = asks().iter().map(|a| a.message()).collect();
        for m in &good {
            assert!(allowed(m).is_ok());
        }
        // Every first byte, every byte 3 (what is sent after the address) and every
        // command, in both forms.
        for first in [0x00, REQUEST, 0xAE, 0xAF] {
            for to_send in 0..=255u8 {
                for command in 0..=255u8 {
                    for len in [1u8, 2] {
                        let mut plain = [0; WRITTEN];
                        plain[1..7].copy_from_slice(&[first, 0, len + 1, to_send, CHIP, command]);
                        assert_eq!(allowed(&plain).is_ok(), good.contains(&plain), "{plain:02X?}");
                        for page in [0, 4, 5] {
                            let mut rail = [0; WRITTEN];
                            rail[1..10].copy_from_slice(&[
                                first, 0, len + 2, to_send, CHIP, PAGE_READ, 2, page, command,
                            ]);
                            assert_eq!(allowed(&rail).is_ok(), good.contains(&rail), "{rail:02X?}");
                        }
                    }
                }
            }
        }
        for hex in [
            // Fan control, PMBus commands 3A to 3F, plain and on a rail.
            "AD 00 03 01 60 3B",
            "AD 00 04 04 60 06 02 00 3B",
            // Writes: more bytes after the address than a read sends.
            "AD 00 01 02 60 03",
            "AD 00 01 03 60 3B 64",
            "AD 00 01 02 60 3A 00",
            // NZXT CAM's own messages and its maker's command DC.
            "AE 00 03 01 60 8E",
            "AF 01 03 01 60 8E",
            "AD 00 03 01 60 DC",
            // A page that isn't a rail.
            "AD 00 04 04 60 06 02 05 8B",
            // Another address.
            "AD 00 03 01 61 8E",
            // A byte after the request.
            "AD 00 03 01 60 8E 01",
        ] {
            assert!(allowed(&written(hex, 64)).is_err(), "{hex}");
        }
        for m in &good {
            assert!(allowed(&m[1..]).is_err(), "without the report id");
            let mut longer = m.to_vec();
            longer.push(0);
            assert!(allowed(&longer).is_err(), "longer");
            for at in [0, 2, 64] {
                let mut other = *m;
                other[at] ^= 1;
                assert!(allowed(&other).is_err(), "byte {at}");
            }
        }
    }

    #[test]
    fn only_its_own_ids_and_reports_are_opened() {
        use crate::laptop_usb::tests::descriptor;
        let mut both = descriptor(Kind::Output, None, 64);
        both.extend(descriptor(Kind::Input, None, 64));
        assert!(check_descriptor(&both).is_ok());
        let mut with_id = descriptor(Kind::Output, Some(1), 64);
        with_id.extend(descriptor(Kind::Input, Some(1), 64));
        assert!(check_descriptor(&with_id).is_err());
        assert!(check_descriptor(&descriptor(Kind::Input, None, 64)).is_err());
        assert!(check_descriptor(&[]).is_err());
        let ids: Vec<(u16, Option<u16>)> = SUPPORTED.iter().map(|e| (e.vid, e.pid)).collect();
        assert_eq!(ids, [(0x7793, Some(0x5911)), (0x7793, Some(0x5912)), (0x7793, Some(0x2500))]);
        assert!(SUPPORTED.iter().all(|e| e.experimental));
    }

    /// Checked before the device is opened, so nothing goes out to it.
    #[test]
    fn an_entry_a_device_rule_makes_is_refused() {
        for e in SUPPORTED {
            assert!(own_ids(VID, e.pid.unwrap(), e).is_ok(), "{}", e.name);
        }
        // A rule that gives this driver other ids, or every product id.
        let rule = |vid, pid| SupportedDevice { vid, pid, ..SUPPORTED[0] };
        for (vid, pid, entry) in [
            (VID, 0x5913, rule(VID, Some(0x5913))),
            (0x1E71, 0x2500, rule(0x1E71, Some(0x2500))),
            (VID, 0x2500, rule(VID, None)),
            (VID, 0x5911, rule(VID, None)),
            // Its own ids under another of its entries, or under another driver.
            (VID, 0x2500, SUPPORTED[0]),
            (VID, 0x2500, SupportedDevice { driver: "msi_psu", ..SUPPORTED[2] }),
            (0x1E71, 0x2500, SUPPORTED[2]),
        ] {
            assert!(own_ids(vid, pid, &entry).is_err(), "{vid:04x}:{pid:04x} as {entry:?}");
        }
    }
}
