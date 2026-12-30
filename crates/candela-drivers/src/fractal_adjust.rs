//! Fractal Design's Adjust Pro Hub and Radius cooler: what their fans do. Readings
//! only.
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! description in
//! [`docs/protocols/fractal-adjust.md`](../../../docs/protocols/fractal-adjust.md)
//! and Candela's own code alone; section numbers in comments are that description's.
//!
//! What it drives: the speed and duty of each port, and the duty that the
//! motherboard asks for.
//!
//! The protocol in short: HID output report 02 of 64 bytes with a group and a
//! command, answered by input report 02 with the same two bytes and a status.
//!
//! The quirks:
//!
//! - **No fan speed is set.** The hub has no message for it: it turns the
//!   motherboard's signal into a duty for each port, by tables that it keeps. So the
//!   speed is set on the motherboard header the hub hangs on. [`allowed`] knows the
//!   six questions of section 6, checked right before the only write.
//! - Its lamps are a HID collection of their own and stay with
//!   [`crate::hid_lamparray`] ([`crate::BESIDE_LAMPS`]); if the hub doesn't let
//!   Dynamic Lighting have them, the device page says so.
//! - Fractal's web configurator may ask at the same time: its answers are skipped.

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
pub const DRIVER: &str = "fractal_adjust";
const VENDOR: &str = "Fractal Design";
const VID: u16 = 0x36BC;
const HUB: u16 = 0x1002;
const RADIUS: u16 = 0x1003;

/// How long an answer may take (section 8).
const ANSWER: Duration = Duration::from_secs(2);
/// How often the ports' state is asked for (section 7).
const STATE_EVERY: Duration = Duration::from_secs(10);
/// The bytes of a report with its id.
const REPORT: usize = 64;
const ID: u8 = 2;
const PORTS: usize = 4;

type Ask = [u8; 2];
const STATE: Ask = [0xD1, 0x01];
const TABLE: Ask = [0xD1, 0x02];
const DUTY: Ask = [0xD1, 0x04];
const SPEED: Ask = [0xD1, 0x05];
const FIRMWARE: Ask = [0xF1, 0x01];
const LIGHTING: Ask = [0xF1, 0x14];

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface: None,
        usage_page: Some(0xFF00),
        usage: Some(1),
        collection: None,
        experimental: true,
    }
}

/// Fractal's development id 1001 is left out: nobody has such a hub.
pub const SUPPORTED: &[SupportedDevice] = &[entry(HUB, "Adjust Pro Hub"), entry(RADIUS, "Radius")];

fn message(ask: Ask, port: u8) -> [u8; REPORT] {
    let mut m = [0u8; REPORT];
    m[..4].copy_from_slice(&[ID, ask[0], ask[1], port]);
    m
}

/// The allow-list: the reads of section 6.
fn allowed(report: &[u8]) -> Result<(), String> {
    let known = [STATE, DUTY, SPEED, FIRMWARE, LIGHTING]
        .iter()
        .any(|&a| report == message(a, 0))
        || (0..PORTS as u8).any(|p| report == message(TABLE, p));
    known
        .then_some(())
        .ok_or_else(|| refused(report, "not a read of this hub"))
}

struct Hub<I> {
    io: I,
    info: DeviceInfo,
    /// What the ports are called.
    names: &'static [&'static str],
    /// The motherboard's duty and each port's.
    duties: [u8; PORTS + 1],
    speeds: [u16; PORTS],
    /// Whether the motherboard's signal or a port is in trouble, and when it was read.
    faults: Option<([bool; PORTS + 1], Instant)>,
    /// Whether the hub lets Windows' Dynamic Lighting have its lights.
    lights_open: Option<bool>,
}

impl<I: HidIo> Hub<I> {
    fn open(io: I, pid: u16, info: DeviceInfo) -> DeviceResult<Self> {
        let mut hub = Self {
            io,
            info,
            names: if pid == RADIUS {
                &["Pump", "Fans"]
            } else {
                &["Port 1", "Port 2", "Port 3", "Port 4"]
            },
            duties: [0; PORTS + 1],
            speeds: [0; PORTS],
            faults: None,
            lights_open: None,
        };
        hub.wake()?;
        hub.read()?;
        Ok(hub)
    }

    /// One question and its answer from the status byte on. The fan group's values
    /// count whatever the status says (section 5).
    fn ask(&mut self, ask: Ask, port: u8) -> DeviceResult<Vec<u8>> {
        let report = message(ask, port);
        allowed(&report).map_err(DeviceError::Protocol)?;
        drain(&mut self.io)?;
        self.io.write(&report)?;
        let r = answer(&mut self.io, ANSWER, |r| {
            (r.len() == REPORT && r[..3] == [ID, ask[0], ask[1]]).then(|| r[3..].to_vec())
        })?;
        if r[0] != 0 {
            tracing::debug!(
                "{}: {ask:02X?} answered with status {}",
                self.info.name,
                r[0]
            );
        }
        Ok(r)
    }

    /// A read whose answer the fans can do without.
    fn optional(&mut self, ask: Ask, port: u8) -> DeviceResult<Option<Vec<u8>>> {
        match self.ask(ask, port) {
            Ok(r) => Ok(Some(r)),
            Err(DeviceError::Timeout) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// A port's table: the motherboard's duty and the fan's, pair by pair.
fn table(r: &[u8]) -> Option<Vec<(u8, u8)>> {
    let points = usize::from(*r.get(2)?);
    let pairs = r.get(3..3 + 2 * points)?;
    (r[0] == 0 && points > 0).then(|| pairs.chunks_exact(2).map(|p| (p[0], p[1])).collect())
}

impl<I: HidIo> Source for Hub<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        vec![
            "Untested. Candela only reads this device: the motherboard header it hangs on sets \
             its speed."
                .into(),
        ]
    }

    /// The firmware, the tables and the permission for the lights, once.
    fn wake(&mut self) -> DeviceResult<()> {
        let r = self.ask(FIRMWARE, 0)?;
        self.info.firmware = {
            let text: String = r[1..17]
                .iter()
                .take_while(|&&b| b != 0)
                .map(|&b| b as char)
                .collect();
            let text = text.trim();
            (r[0] == 0 && !text.is_empty() && text.chars().all(|c| c.is_ascii_graphic()))
                .then(|| text.to_string())
        };
        for port in 0..self.names.len() {
            if let Some(t) = self.optional(TABLE, port as u8)?.as_deref().and_then(table) {
                let t: Vec<String> = t.iter().map(|(a, b)| format!("{a}>{b}")).collect();
                tracing::info!(
                    "{} {}: motherboard % > its duty %: {}",
                    self.info.name,
                    self.names[port],
                    t.join(", ")
                );
            }
        }
        // By firmware the answer is where the status is, or right after it.
        self.lights_open = self
            .optional(LIGHTING, 0)?
            .and_then(|r| match (r[0], r[1]) {
                (1, _) | (_, 1) => Some(true),
                (0, 0) => Some(false),
                _ => None,
            });
        self.faults = None;
        Ok(())
    }

    fn read(&mut self) -> DeviceResult<()> {
        let duties = self.ask(DUTY, 0)?;
        let speeds = self.ask(SPEED, 0)?;
        self.duties.copy_from_slice(&duties[1..=PORTS + 1]);
        for (rpm, r) in self.speeds.iter_mut().zip(speeds[1..].chunks_exact(2)) {
            *rpm = u16::from_be_bytes([r[0], r[1]]);
        }
        if self
            .faults
            .is_none_or(|(_, at)| at.elapsed() >= STATE_EVERY)
        {
            let r = self.ask(STATE, 0)?;
            let mut faults = [false; PORTS + 1];
            for (f, &b) in faults.iter_mut().zip(&r[1..]) {
                *f = b == 1;
            }
            self.faults = Some((faults, Instant::now()));
        }
        Ok(())
    }

    fn sensors(&self) -> Vec<SensorReading> {
        let load = |key: &str, label: String, v: u8| {
            sensor(&self.info, key, SensorKind::Load, label, f64::from(v))
        };
        let mut out = vec![load(
            "motherboard_duty",
            "Motherboard duty".into(),
            self.duties[0],
        )];
        for (i, name) in self.names.iter().enumerate() {
            let n = i + 1;
            out.push(sensor(
                &self.info,
                &format!("port{n}_speed"),
                SensorKind::Fan,
                *name,
                f64::from(self.speeds[i]),
            ));
            out.push(load(
                &format!("port{n}_duty"),
                format!("{name} duty"),
                self.duties[n],
            ));
        }
        out.retain(|s| s.kind != SensorKind::Load || s.value <= 100.0);
        out
    }

    /// No motherboard signal comes before lights that stay dark.
    fn warning(&self) -> Option<String> {
        if self.duties[0] == 0 && self.faults.is_some_and(|(f, _)| f[0]) {
            return Some(
                "No signal from the motherboard: plug the hub's PWM cable into a fan header."
                    .into(),
            );
        }
        (self.lights_open == Some(false)).then(|| {
            "Its lights don't listen to Dynamic Lighting: allow it in Fractal's configurator \
             (adjust.fractal-design.com)."
                .into()
        })
    }
}

/// Opens the vendor page's collection of a hub once its reports fit.
pub fn open(api: &HidApi, found: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_device(api, found, entry), Vec::new())
}

fn open_device(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let pid = found.product_id();
    if found.vendor_id() != VID || entry.pid != Some(pid) {
        return Err(format!("{DRIVER}: opens each id only as itself"));
    }
    let io = hid_util::open_device(api, found)?;
    check_descriptor(&report_descriptor(&io)?)?;
    let kind = if pid == RADIUS {
        DeviceKind::Cooler
    } else {
        DeviceKind::Controller
    };
    let id = hid_util::device_id(DRIVER, found);
    let info = describe(found, id, (VENDOR, entry.name), kind, DRIVER);
    let hub = Hub::open(io, pid, info).map_err(|e| format!("{VENDOR} {}: {e}", entry.name))?;
    Ok(Box::new(ReadOnly::new(hub)))
}

/// Output and input report 02 with 63 bytes after the id (section 3).
fn check_descriptor(desc: &[u8]) -> Result<(), String> {
    let lens = [Kind::Output, Kind::Input].map(|k| report_len(desc, k, ID));
    if lens != [Some(REPORT); 2] {
        return Err(format!(
            "its reports ({lens:?}) aren't the hub's; Candela sends nothing to it"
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

    fn reply(hex: &str) -> Vec<Vec<u8>> {
        vec![packet(hex, 64)]
    }

    /// The motherboard asks for 40 %; ports 1 and 2 turn.
    fn hub(m: &[u8]) -> Vec<Vec<u8>> {
        match [m[1], m[2]] {
            STATE => reply("02 D1 01 00 00 00 00 01 01"),
            TABLE => reply("02 D1 02 00 01 02 00 00 64 64"),
            DUTY => reply("02 D1 04 00 28 14 32 00 00"),
            SPEED => reply("02 D1 05 00 03 E8 04 B0 00 00 00 00"),
            FIRMWARE => reply("02 F1 01 00 31 2E 32 2E 33"),
            LIGHTING => reply("02 F1 14 00 01"),
            _ => Vec::new(),
        }
    }

    type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;

    fn opened(pid: u16, rule: Rule) -> Hub<Answering<Rule>> {
        let io = Answering {
            mock: MockIo::new(),
            rule,
        };
        Hub::open(io, pid, test_info(DRIVER)).unwrap()
    }

    #[test]
    fn messages_match_the_golden_packets() {
        for (got, hex) in [
            (message(FIRMWARE, 0), "02 F1 01"),
            (message(STATE, 0), "02 D1 01"),
            (message(DUTY, 0), "02 D1 04"),
            (message(SPEED, 0), "02 D1 05"),
            (message(TABLE, 0), "02 D1 02 00"),
            (message(LIGHTING, 0), "02 F1 14"),
        ] {
            assert_eq!(got.to_vec(), packet(hex, 64));
        }
    }

    #[test]
    fn a_hub_is_opened_and_read() {
        let mut h = opened(HUB, Box::new(hub));
        assert_eq!(h.info.firmware.as_deref(), Some("1.2.3"));
        assert_eq!(h.warning(), None);
        let heads: Vec<[u8; 3]> =
            h.io.mock
                .writes()
                .iter()
                .map(|w| [w[1], w[2], w[3]])
                .collect();
        assert_eq!(
            heads,
            [
                [0xF1, 1, 0],
                [0xD1, 2, 0],
                [0xD1, 2, 1],
                [0xD1, 2, 2],
                [0xD1, 2, 3],
                [0xF1, 0x14, 0],
                [0xD1, 4, 0],
                [0xD1, 5, 0],
                [0xD1, 1, 0]
            ]
        );
        let s = h.sensors();
        assert_eq!(value(&s, "motherboard_duty"), Some(40.0));
        assert_eq!(value(&s, "port1_speed"), Some(1000.0));
        assert_eq!(value(&s, "port1_duty"), Some(20.0));
        assert_eq!(value(&s, "port2_speed"), Some(1200.0));
        assert_eq!(value(&s, "port4_speed"), Some(0.0));
        // From then on two questions a round; the state only every ten seconds.
        h.io.mock.clear();
        h.read().unwrap();
        assert_eq!(h.io.mock.writes().len(), 2);
        h.faults.as_mut().unwrap().1 -= STATE_EVERY;
        h.read().unwrap();
        assert_eq!(h.io.mock.writes().len(), 5);
    }

    #[test]
    fn the_radius_has_a_pump_and_fans() {
        let h = opened(RADIUS, Box::new(hub));
        let labels: Vec<String> = h.sensors().into_iter().map(|s| s.label).collect();
        assert_eq!(
            labels,
            ["Motherboard duty", "Pump", "Pump duty", "Fans", "Fans duty"]
        );
    }

    #[test]
    fn a_missing_cable_and_locked_lights_are_told() {
        let h = opened(
            HUB,
            Box::new(|m| match [m[1], m[2]] {
                STATE => reply("02 D1 01 00 01"),
                DUTY => reply("02 D1 04"),
                _ => hub(m),
            }),
        );
        assert!(h.warning().unwrap().contains("PWM cable"));
        let locked = |hex: &'static str| {
            opened(
                HUB,
                Box::new(move |m| match [m[1], m[2]] {
                    LIGHTING => reply(hex),
                    _ => hub(m),
                }),
            )
            .warning()
        };
        assert!(
            locked("02 F1 14 00 00")
                .unwrap()
                .contains("Dynamic Lighting")
        );
        // The other firmware's place for the answer.
        assert_eq!(locked("02 F1 14 01"), None);
    }

    #[test]
    fn other_programs_answers_are_skipped() {
        let mut h = opened(
            HUB,
            Box::new(|m| {
                let mut r = reply("02 A4 01 00 63 63 63 63 63");
                r.extend(hub(m));
                r
            }),
        );
        h.read().unwrap();
        assert_eq!(value(&h.sensors(), "motherboard_duty"), Some(40.0));
    }

    #[test]
    fn nothing_that_changes_something_can_go_out() {
        let good = [STATE, TABLE, DUTY, SPEED, FIRMWARE, LIGHTING];
        for group in 0..=255u8 {
            for command in 0..=255u8 {
                let ok = allowed(&message([group, command], 0)).is_ok();
                assert_eq!(
                    ok,
                    good.contains(&[group, command]),
                    "{group:02X} {command:02X}"
                );
            }
        }
        assert!(allowed(&message(TABLE, 4)).is_err());
        assert!(allowed(&message(DUTY, 1)).is_err());
        let mut m = message(SPEED, 0);
        m[63] = 1;
        assert!(allowed(&m).is_err());
        assert!(allowed(&message(SPEED, 0)[..63]).is_err());
    }

    #[test]
    fn its_lamps_stay_with_the_lamparray_driver() {
        for d in SUPPORTED {
            let part = |usage_page, usage| {
                let i = Interface {
                    vid: VID,
                    pid: d.pid.unwrap(),
                    number: 0,
                    usage_page,
                    usage,
                    collection: None,
                };
                crate::Matcher::new(&[]).find(&i).map(|m| m.entry.driver)
            };
            assert_eq!(part(0x59, 1), Some(crate::hid_lamparray::DRIVER));
            assert_eq!(part(0xFF00, 1), Some(DRIVER));
            assert_eq!(part(0xFF00, 2), None);
            assert!(!crate::claimed(VID, d.pid.unwrap(), &[]));
        }
    }

    #[test]
    fn a_device_with_other_reports_is_left_alone() {
        let desc = |id: u8, n: u8| {
            vec![
                0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, id, 0x15, 0x00, 0x26, 0xFF, 0x00,
                0x75, 0x08, 0x95, n, 0x09, 0x01, 0x81, 0x02, 0x09, 0x01, 0x91, 0x02, 0xC0,
            ]
        };
        assert!(check_descriptor(&desc(2, 63)).is_ok());
        assert!(check_descriptor(&desc(2, 8)).is_err());
        assert!(check_descriptor(&desc(1, 63)).is_err());
    }
}
