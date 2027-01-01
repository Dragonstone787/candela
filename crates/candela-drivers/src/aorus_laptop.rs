//! The keyboards of Gigabyte's AORUS 17X, 15 BKF and 16X laptops, in one colour.
//!
//! **Experimental.** Nobody has run it on a real laptop yet. Built from
//! `docs/protocols/aorus-laptops.md` (section numbers in comments are its) and
//! Candela's own code alone.
//!
//! The protocol in short: feature reports of 8 bytes without a report id, sent as
//! `00` and the 8 bytes, on USB interface 3 (usage page FF01, usage 01). One "direct"
//! message sets the whole keyboard's colour and brightness; byte 7 is FF minus the
//! sum of the others. Nothing is ever read.
//!
//! The quirks:
//!
//! - Whether the controller writes the direct message to its flash isn't known
//!   (question 1), so the keyboard only gets lighting that stands still
//!   ([`candela_core::OutputMode::Still`]): a colour once it has settled, at most one
//!   a second, never the one it shows already, nothing at start, stop or sleep.
//! - The brightness byte is always full (50); Candela's brightness scales the colour.
//!   Black goes out as golden packet 4: black at brightness 0.
//! - Each laptop has a second device, the "backlight" (`7A42`, `7A44`, `8012`), which
//!   has no direct message: every way to colour it is assumed to save. This driver
//!   never opens it ([`LEFT_ALONE`]), not even as a device a rule names.
//! - A keyboard that speaks HID LampArray (Windows Dynamic Lighting) is left to that
//!   standard's driver, which lights it live (`laptop_usb::LEAVE_LAMP_ARRAYS`).
//!
//! Never sent (section 11): the effect messages (`08 00 …`), the per-key "custom"
//! upload and its reads, anything to the backlight, the onboard profiles, a
//! brightness above 50 and any other message ([`allowed`]).

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{HidIo, classify};
use crate::laptop_usb::{self, Meta, refused, report_len};
use candela_core::sleep::{NOTE_SAVES_EVERY_COMMAND, SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb, StillWear,
    ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use std::time::Duration;

pub const DRIVER: &str = "aorus_laptop";

/// Gigabyte's vendor id; its GC-USB module (`0414:A100`) is the RGB Fusion driver's.
pub(crate) const VID: u16 = 0x0414;
/// Where the keyboard listens (section 2).
const INTERFACE: i32 = 3;
const PAGE: u16 = 0xFF01;
const USAGE: u16 = 0x0001;

/// The keyboards of section 2.
const KEYBOARDS: [(u16, &str); 3] = [
    (0x7A3F, "AORUS 17X keyboard"),
    (0x7A43, "AORUS 15 BKF keyboard"),
    (0x8005, "AORUS 16X keyboard"),
];

/// The laptops' second devices, never opened by this driver, and why (sections 1
/// and 11).
pub(crate) const LEFT_ALONE: [(u16, &str); 3] = [
    (
        0x7A42,
        "the AORUS 17X's backlight: it has no direct message, and every way to colour it is assumed to save",
    ),
    (0x7A44, "the AORUS 15 BKF's backlight: every way to colour it is assumed to save"),
    (0x8012, "the AORUS 16X's backlight: every way to colour it is assumed to save"),
];

const fn entry((pid, name): (u16, &'static str)) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Gigabyte",
        name,
        vid: VID,
        pid: Some(pid),
        interface: Some(INTERFACE),
        usage_page: Some(PAGE),
        usage: Some(USAGE),
        collection: None,
        experimental: true,
    }
}

pub const SUPPORTED: &[SupportedDevice] = &[entry(KEYBOARDS[0]), entry(KEYBOARDS[1]), entry(KEYBOARDS[2])];

/// The least time between two colours (sections 7 and 8).
const EVERY: Duration = Duration::from_secs(1);

/// A message as hidapi takes it: `00` (no report id) and 8 bytes (section 3).
const LEN: usize = 9;
const DIRECT: [u8; 2] = [0x08, 0x01];
/// The brightest the keyboard takes (section 8).
const FULL: u8 = 0x32;

/// Byte 7: FF minus the sum of bytes 0–6, modulo 256 (section 5).
fn checksum(data: &[u8]) -> u8 {
    data.iter().fold(0xFFu8, |ck, &b| ck.wrapping_sub(b))
}

/// The direct message (4.1): the whole keyboard `c` at `bright`.
fn direct(c: Rgb, bright: u8) -> [u8; LEN] {
    let mut out = [0, DIRECT[0], DIRECT[1], c.r, c.g, c.b, bright, 0, 0];
    out[8] = checksum(&out[1..8]);
    out
}

/// What Candela sends for a colour: full brightness, black as brightness 0.
fn message(c: Rgb) -> [u8; LEN] {
    if c == Rgb::BLACK {
        direct(c, 0)
    } else {
        direct(c, FULL)
    }
}

/// The allow-list: the direct message with a brightness of at most 50 and its
/// checksum, nothing else (section 11).
fn allowed(r: &[u8]) -> bool {
    r.len() == LEN
        && r[0] == 0
        && r[1..3] == DIRECT
        && r[6] <= FULL
        && r[7] == 0
        && r[8] == checksum(&r[1..8])
}

struct Keyboard<I> {
    io: I,
    info: DeviceInfo,
    zones: [ZoneInfo; 1],
    /// Between `start` and `stop`.
    running: bool,
    /// The colour it was last sent; `None`: not known.
    shown: Option<Rgb>,
}

impl<I: HidIo> Keyboard<I> {
    fn new(io: I, info: DeviceInfo) -> Self {
        Self {
            io,
            info,
            zones: [ZoneInfo::new("Keyboard", 1, ZoneLayout::Single)],
            running: false,
            shown: None,
        }
    }

    /// The only write.
    fn send(&mut self, report: &[u8]) -> DeviceResult<()> {
        if !self.running {
            return Err(DeviceError::Protocol(refused(
                report,
                "Candela doesn't drive the keyboard now (before start or after stop)",
            )));
        }
        if !allowed(report) {
            let why = refused(report, "only the direct message, brightness 0–50");
            tracing::error!("{}: {why}", self.info.name);
            return Err(DeviceError::Protocol(why));
        }
        self.io.send_feature_report(report).map_err(classify)
    }
}

impl<I: HidIo> Device for Keyboard<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::still(EVERY)
            .with_note("Still colours only: whether the keyboard saves them isn't known.")
            .with_note("Keeps the last colour when Candela stops.")
            .with_note("Gigabyte Control Center must not set the lighting at the same time.")
    }

    /// Nothing goes out before there is a colour (section 7).
    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.running = true;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let &[want] = colors else {
            return Err(DeviceError::Protocol(
                "a frame of the wrong length for one light".into(),
            ));
        };
        if self.shown == Some(want) {
            return Ok(());
        }
        self.shown = None;
        self.send(&message(want))?;
        self.shown = Some(want);
        Ok(())
    }

    /// Never: a colour goes out only when it changes.
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn still_wear(&self) -> StillWear {
        StillWear::MAY_STORE
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(NOTE_SAVES_EVERY_COMMAND)
    }

    /// Never, as it may be saved.
    fn show_sleep(&mut self, _: &SleepShow<'_>) -> DeviceResult<()> {
        Err(DeviceError::Unsupported(
            "it may save every change, so nothing is sent for the sleep".into(),
        ))
    }

    /// Nothing goes out: the keyboard keeps the last colour (section 7).
    fn stop(&mut self) -> DeviceResult<()> {
        self.running = false;
        self.shown = None;
        Ok(())
    }
}

/// Behind [`SUPPORTED`], once more, by the device's real ids: only the three
/// keyboards on their interface and collection, whatever entry or device rule
/// matched; never a backlight.
fn admit(vid: u16, pid: u16, number: i32, page: u16, usage: u16) -> Result<&'static str, String> {
    let ids = format!("{vid:04x}:{pid:04x}");
    if let Some((_, why)) = LEFT_ALONE.iter().find(|l| (vid, pid) == (VID, l.0)) {
        return Err(format!("{ids} is {why}; the AORUS driver never opens it"));
    }
    let Some(&(_, name)) = KEYBOARDS.iter().find(|k| (vid, pid) == (VID, k.0)) else {
        return Err(format!(
            "{ids} isn't one of the AORUS keyboards this driver knows, and a device rule can't hand it another"
        ));
    };
    if (number, page, usage) != (INTERFACE, PAGE, USAGE) {
        return Err(format!(
            "{ids}: interface {number}, collection {page:04X}:{usage:04X} isn't its interface 3, FF01:0001"
        ));
    }
    Ok(name)
}

/// Windows lists every collection on its own: the messages go to the one with the
/// feature report of 8 bytes without an id (section 3).
fn check_reports(desc: &[u8]) -> Result<(), String> {
    if report_len(desc, Kind::Feature, 0) == Some(LEN) {
        Ok(())
    } else {
        Err("it has no feature report of 8 bytes without a report id".into())
    }
}

/// Opens one matched HID interface.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, _entry: &'static SupportedDevice) -> Opened {
    (open_keyboard(api, info), Vec::new())
}

fn open_keyboard(api: &HidApi, info: &hidapi::DeviceInfo) -> Result<Box<dyn Device>, String> {
    // By the real USB ids, also when a device rule matched them.
    let name = admit(
        info.vendor_id(),
        info.product_id(),
        info.interface_number(),
        info.usage_page(),
        info.usage(),
    )?;
    // A keyboard that speaks LampArray is refused here (it is that driver's), and
    // the messages go to the collection with the 8-byte feature report.
    let (io, at, ()) = laptop_usb::open_lighting(
        api,
        info,
        |i| (i.interface_number(), i.usage_page(), i.usage()) == (INTERFACE, PAGE, USAGE),
        check_reports,
    )?;
    let meta = Meta::of(DRIVER, &at, false);
    let info = DeviceInfo {
        id: meta.id,
        name: name.to_string(),
        vendor: "Gigabyte".into(),
        kind: DeviceKind::Keyboard,
        driver: DRIVER.into(),
        location: meta.location,
        serial: meta.serial,
        firmware: None,
        product: None,
    };
    Ok(Box::new(Keyboard::new(io, info)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::laptop_usb::tests::{descriptor, packet};
    use crate::rules::DeviceRule;
    use crate::{Interface, Matcher, gigabyte_rgb_fusion2};

    const RED: Rgb = Rgb::new(0xFF, 0, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 0xFF);

    /// A message: `00` and its 8 bytes as the description lists them.
    fn m(hex: &str) -> Vec<u8> {
        packet(&format!("00 {hex}"), LEN)
    }

    fn keyboard() -> (Keyboard<MockIo>, MockIo) {
        let io = MockIo::new();
        let info = DeviceInfo {
            id: format!("{DRIVER}:test"),
            name: KEYBOARDS[0].1.into(),
            vendor: "Gigabyte".into(),
            kind: DeviceKind::Keyboard,
            driver: DRIVER.into(),
            location: "/dev/hidraw9".into(),
            serial: None,
            firmware: None,
            product: None,
        };
        let mut dev = Keyboard::new(io.clone(), info);
        dev.start().unwrap();
        assert!(io.sequence().is_empty(), "nothing at the start");
        (dev, io)
    }

    #[test]
    fn the_golden_packets() {
        assert_eq!(direct(RED, 0x32).to_vec(), m("08 01 FF 00 00 32 00 C5")); // G1
        assert_eq!(direct(BLUE, 0x32).to_vec(), m("08 01 00 00 FF 32 00 C5")); // G2
        assert_eq!(
            direct(Rgb::new(0x12, 0x34, 0x56), 0x19).to_vec(),
            m("08 01 12 34 56 19 00 41")
        ); // G3
        assert_eq!(direct(Rgb::BLACK, 0).to_vec(), m("08 01 00 00 00 00 00 F6")); // G4
        for p in [
            "08 01 FF 00 00 32 00 C5",
            "08 01 00 00 FF 32 00 C5",
            "08 01 12 34 56 19 00 41",
            "08 01 00 00 00 00 00 F6",
        ] {
            assert!(allowed(&m(p)), "{p}");
        }
    }

    #[test]
    fn a_colour_goes_out_once_and_black_as_dark() {
        let (mut dev, io) = keyboard();
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(io.features(), [m("08 01 FF 00 00 32 00 C5")]);
        io.clear();
        dev.write_frame(&[RED]).unwrap();
        assert!(io.features().is_empty(), "the colour it shows already");
        dev.write_frame(&[Rgb::BLACK]).unwrap();
        assert_eq!(io.features(), [m("08 01 00 00 00 00 00 F6")]);
        io.clear();
        assert!(dev.write_frame(&[RED, RED]).is_err());
        dev.stop().unwrap();
        assert!(io.features().is_empty(), "nothing at the stop");
        assert!(dev.write_frame(&[BLUE]).is_err());
        assert!(io.features().is_empty());
    }

    #[test]
    fn still_colours_only_and_nothing_for_the_sleep() {
        let (mut dev, io) = keyboard();
        assert_eq!(dev.capabilities().output.still(), Some(EVERY));
        assert_eq!(dev.still_wear(), StillWear::MAY_STORE);
        assert_eq!(dev.resend(), Resend::NEVER);
        assert!(!dev.sleep_lighting().any());
        assert!(dev.show_sleep(&SleepShow::Off).is_err());
        assert!(io.features().is_empty());
    }

    #[test]
    fn nothing_forbidden_passes() {
        let forbidden = [
            // Effects: static, wave, custom (the per-key upload's first message).
            m("08 00 01 05 32 01 00 BF"),
            m("08 00 03 05 32 01 01 BC"),
            m("08 00 33 01 32 05 01 8B"),
            // The upload's other messages.
            m("92 00 00 00 00 00 00 6D"),
            m("12 00 00 08 00 00 00 E5"),
            // Brightness above 50, a wrong checksum, byte 6 set.
            m("08 01 FF 00 00 33 00 C4"),
            m("08 01 FF 00 00 32 00 C6"),
            m("08 01 FF 00 00 31 01 C5"),
            // Without the 00, or with a report id, or longer.
            packet("08 01 FF 00 00 32 00 C5", 8),
            packet("08 08 01 FF 00 00 32 00 C5", LEN),
            packet("00 08 01 FF 00 00 32 00 C5 00", 10),
        ];
        for r in &forbidden {
            assert!(!allowed(r), "{r:02X?}");
        }
        // And none reaches the keyboard.
        let (mut dev, io) = keyboard();
        for r in &forbidden {
            assert!(dev.send(r).is_err());
        }
        assert!(io.features().is_empty());
    }

    #[test]
    fn only_the_keyboards_are_opened_never_a_backlight() {
        let matcher = Matcher::new(&[]);
        let on = |pid, number, page, usage| {
            matcher
                .find(&Interface::new(VID, pid, number, page, usage, "/dev/hidraw2"))
                .map(|m| m.entry.driver)
        };
        for (pid, name) in KEYBOARDS {
            assert_eq!(on(pid, 3, PAGE, USAGE), Some(DRIVER), "{name}");
            assert_eq!(admit(VID, pid, 3, PAGE, USAGE), Ok(name));
            // A keyboard that speaks LampArray: that collection is the LampArray
            // driver's, which lights it live (`open` refuses such a keyboard).
            assert_eq!(on(pid, 3, 0x59, 0x01), Some(crate::hid_lamparray::DRIVER), "{name}");
            assert!(!crate::claimed(VID, pid, &[]), "{name}");
            for (number, page, usage) in [(2, PAGE, USAGE), (3, 0xFF02, USAGE), (3, PAGE, 0x0002), (3, 0x59, 0x01)] {
                assert_ne!(on(pid, number, page, usage), Some(DRIVER), "{name}");
                assert!(admit(VID, pid, number, page, usage).is_err(), "{name}");
            }
        }
        for (pid, why) in LEFT_ALONE {
            for number in 0..=4 {
                assert_eq!(on(pid, number, PAGE, USAGE), None, "{why}");
            }
            let e = admit(VID, pid, 3, PAGE, USAGE).unwrap_err();
            assert!(e.contains("backlight") && e.contains("never opens"), "{e}");
        }
        // The GC-USB module stays the RGB Fusion driver's; other ids are no one's.
        assert_eq!(on(0xA100, 0, 0xFF89, 0x00CC), Some(gigabyte_rgb_fusion2::DRIVER));
        assert!(admit(VID, 0xA100, 0, 0xFF89, 0x00CC).is_err());
        for pid in [0x7A40, 0x7A41, 0x8006, 0x8011] {
            assert_eq!(on(pid, 3, PAGE, USAGE), None, "{pid:04x}");
        }
        assert!(admit(0x0415, 0x7A3F, 3, PAGE, USAGE).is_err());
        assert!(laptop_usb::LEAVE_LAMP_ARRAYS.contains(&DRIVER));
    }

    /// A device rule can't give a backlight to this driver: the rule's checks refuse
    /// it with the backlight's reason ([`crate::rules::NEVER_OPEN`]), and the driver
    /// refuses it by its real ids as well. Nor can a rule hand a keyboard's ids to
    /// another driver.
    #[test]
    fn a_device_rule_cant_open_a_backlight() {
        let rule = |usb: &str, like: &str| {
            DeviceRule::parse(
                &serde_json::json!({
                    "id": "test.aorus", "name": "Test",
                    "usb": { "vid": "0414", "pid": usb }, "like": { "vid": "0414", "pid": like }
                })
                .to_string(),
            )
        };
        let e = rule("7a42", "7a3f").unwrap_err();
        assert!(e.ends_with("a rule can't open it") && e.contains("backlight"), "{e}");
        assert!(admit(VID, 0x7A42, 3, PAGE, USAGE).is_err());
        for (usb, like) in [("7a3f", "a100"), ("8005", "7a43")] {
            assert!(rule(usb, like).unwrap_err().contains("already supports"), "{usb}");
        }
    }

    #[test]
    fn the_report_descriptor_must_have_the_message() {
        assert!(check_reports(&descriptor(Kind::Feature, None, 8)).is_ok());
        assert!(check_reports(&descriptor(Kind::Feature, None, 64)).is_err());
        assert!(check_reports(&descriptor(Kind::Feature, Some(0x08), 8)).is_err());
        assert!(check_reports(&descriptor(Kind::Output, None, 8)).is_err());
    }
}
