//! The rev lights of Logitech's classic wheels: the G29, the G27, and the G923 for
//! PlayStation and PC in its PC mode.
//!
//! **Experimental.** Nobody has run it on a wheel yet.
//!
//! # Clean room
//!
//! Built from Candela's protocol description, `docs/protocols/sim-wheels.md`
//! (variant L), and Candela's own code only. Section numbers in comments are that
//! description's.
//!
//! # What it sends
//!
//! One output report without a report id on interface 0, 7 bytes: `F8 12`, the lit
//! steps (bits 0 to 4, bit 0 the outermost), four zeros. It goes out when the steps
//! change, at most 60 times a second, and with no step lit at start and at stop.
//!
//! The same report carries the wheel's force feedback, so nothing else can be sent:
//! [`rev_report`] is the only thing that makes a report, and [`allowed`] checks
//! each one right before the write. Nothing is read.
//!
//! # What isn't opened
//!
//! A G923 in PlayStation mode (C267) and a wheel that shows an older wheel's id wait
//! for Logitech's software or the Linux driver to switch them: the switch is a mode
//! change Candela never sends (sections 7.6 and 11). The HID++ wheels (G920, G923
//! for Xbox, G PRO, RS50) aren't driven: writing to them is said to cut the force
//! feedback in a game (section 3.4).
//!
//! On Linux the driver's option that shows force on the rev lights overwrites
//! Candela's (section 12); G HUB does the same with the games it knows.

use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb, ZoneInfo,
    ZoneLayout,
};
use hidapi::HidApi;

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo, classify};
use crate::rev_lights::lit;

pub const DRIVER: &str = "logitech_wheel";
const VENDOR: &str = "Logitech";
const STEPS: usize = 5;
const MAX_FPS: f32 = 60.0;

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: 0x046D,
        pid: Some(pid),
        // The joystick (sections 2.3 and 3.3).
        interface: Some(0),
        usage_page: Some(0x0001),
        usage: Some(0x0004),
        collection: None,
        experimental: true,
    }
}

pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0xC24F, "G29 Driving Force"),
    entry(0xC29B, "G27"),
    entry(0xC266, "G923 (PlayStation/PC, PC mode)"),
];

/// A report as hidapi takes it on every system: a 00 for "no report id" in front.
type Report = [u8; 8];

fn rev_report(steps: u8) -> Report {
    [0x00, 0xF8, 0x12, steps & 0x1F, 0, 0, 0, 0]
}

/// The allow-list (sections 6 and 11): the rev lights and nothing else.
fn allowed(report: &[u8]) -> bool {
    matches!(report, [0x00, 0xF8, 0x12, 0..=0x1F, 0, 0, 0, 0])
}

struct Wheel<I> {
    io: I,
    info: DeviceInfo,
    zones: [ZoneInfo; 1],
    /// The steps the wheel shows; `None` when that isn't sure.
    shown: Option<u8>,
}

impl<I: HidIo> Wheel<I> {
    fn new(io: I, info: DeviceInfo) -> Self {
        Self {
            io,
            info,
            zones: [ZoneInfo::new("Rev lights", STEPS, ZoneLayout::Linear)],
            shown: None,
        }
    }

    /// The only write.
    fn send(&mut self, report: &[u8]) -> DeviceResult<()> {
        if !allowed(report) {
            debug_assert!(false, "not on the allow-list: {report:02x?}");
            return Err(DeviceError::Unsupported(
                "this message isn't on the driver's allow-list".into(),
            ));
        }
        self.io.write(report).map(drop).map_err(classify)
    }

    fn show(&mut self, steps: u8) -> DeviceResult<()> {
        if self.shown == Some(steps) {
            return Ok(());
        }
        self.shown = None;
        self.send(&rev_report(steps))?;
        self.shown = Some(steps);
        Ok(())
    }
}

impl<I: HidIo> Device for Wheel<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(MAX_FPS)
            .with_note("Untested. Never touches force feedback.")
            .with_note("The rev lights have their own fixed colours: on or off only.")
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.show(0)
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != STEPS {
            return Err(DeviceError::Protocol(
                "a frame of the wrong length for this wheel".into(),
            ));
        }
        self.show(lit(colors) as u8)
    }

    /// Once more after the last change, then quiet: the wheel keeps what it shows.
    fn resend(&self) -> Resend {
        Resend {
            every: None,
            ..Resend::DEFAULT
        }
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.show(0)
    }
}

/// Opens interface 0 of a wheel in its own mode.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let io = hid_util::open_device(api, info)?;
    let meta = DeviceInfo {
        id: hid_util::device_id(DRIVER, info),
        name: format!("{VENDOR} {}", entry.name),
        vendor: VENDOR.into(),
        kind: DeviceKind::Controller,
        driver: DRIVER.into(),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        firmware: None,
        product: None,
    };
    Ok(Box::new(Wheel::new(io, meta)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;

    fn wheel() -> (MockIo, Wheel<MockIo>) {
        let io = MockIo::new();
        let info = DeviceInfo {
            id: "logitech_wheel:test".into(),
            name: "Logitech G29 Driving Force".into(),
            vendor: VENDOR.into(),
            kind: DeviceKind::Controller,
            driver: DRIVER.into(),
            location: "test".into(),
            serial: None,
            firmware: None,
            product: None,
        };
        (io.clone(), Wheel::new(io, info))
    }

    const OFF: Report = [0, 0xF8, 0x12, 0x00, 0, 0, 0, 0];

    #[test]
    fn golden_packets() {
        let (io, mut d) = wheel();
        d.start().unwrap();
        let red = Rgb::new(255, 0, 0);
        let bar = |n: usize| -> Vec<Rgb> {
            (0..5)
                .map(|i| if i < n { red } else { Rgb::BLACK })
                .collect()
        };
        d.write_frame(&bar(2)).unwrap();
        d.write_frame(&bar(2)).unwrap();
        d.write_frame(&bar(5)).unwrap();
        d.stop().unwrap();
        // L1, L2 (once: the steps didn't change), L3, L1.
        assert_eq!(
            io.writes(),
            [
                OFF.to_vec(),
                vec![0, 0xF8, 0x12, 0x03, 0, 0, 0, 0],
                vec![0, 0xF8, 0x12, 0x1F, 0, 0, 0, 0],
                OFF.to_vec(),
            ]
        );
        assert!(io.features().is_empty() && io.control_outputs().is_empty());
    }

    #[test]
    fn nothing_but_the_rev_lights_can_be_sent() {
        for steps in 0..=255 {
            assert!(allowed(&rev_report(steps)));
        }
        // Section 11's rows: forces, springs, ranges, mode switches.
        for row in [
            "11 08 80 80 00 00 00",
            "13 00 00 00 00 00 00",
            "14 00 00 00 00 00 00",
            "F5 00 00 00 00 00 00",
            "FE 0D 07 07 FF 00 00",
            "FE 03 07 07 FF 00 00",
            "F8 81 84 03 00 00 00",
            "F8 02 00 00 00 00 00",
            "F8 03 00 00 00 00 00",
            "81 0B 00 00 00 00 00",
            "F8 09 05 01 01 00 00",
            "F8 0A 00 00 00 00 00",
            "F8 01 00 00 00 00 00",
            "F8 10 00 00 00 00 00",
            "F8 12 20 00 00 00 00",
            "F8 12 1F 01 00 00 00",
        ] {
            let bytes = |s: &str| -> Vec<u8> {
                s.split(' ')
                    .map(|b| u8::from_str_radix(b, 16).unwrap())
                    .collect()
            };
            let mut report = vec![0];
            report.extend(bytes(row));
            assert!(!allowed(&report), "{row}");
        }
        assert!(!allowed(&[0x30, 0xF8, 0x09, 0x07, 0x01, 0x01, 0, 0]));
        assert!(!allowed(&[0, 0xF8, 0x12, 0x01]));
        // Every first two bytes but F8 12.
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                assert_eq!(allowed(&[0, a, b, 0, 0, 0, 0, 0]), (a, b) == (0xF8, 0x12));
            }
        }
    }

    #[test]
    fn only_the_classic_wheels_joystick_is_matched() {
        let pids: Vec<_> = SUPPORTED.iter().map(|e| e.pid.unwrap()).collect();
        assert_eq!(pids, [0xC24F, 0xC29B, 0xC266]);
        for e in SUPPORTED {
            assert_eq!(
                (e.interface, e.usage_page, e.usage),
                (Some(0), Some(1), Some(4))
            );
        }
    }
}
