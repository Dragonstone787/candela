//! Gigabyte's AORUS M2 mouse (`1044:7a40`), over HID: its one light, live.
//!
//! **Experimental**, untested on real hardware. Built from the clean-room
//! description
//! [`docs/protocols/aorus-peripherals.md`](../../../docs/protocols/aorus-peripherals.md)
//! alone (the section numbers below are that file's) and Candela's own code.
//!
//! # Protocol
//!
//! One 8-byte feature report a change, `CD 00`, red, green, blue, `00 00 00`, whose
//! first byte is its report id (section 3). Nothing is read back. Brightness can't be
//! given in it: Candela's colours come scaled already. The mouse's own-mode message
//! that O sends before its live colours is left out (question 2), and no message is
//! known that gives the mouse back (question 3): at a stop nothing goes out, and
//! the last colour stays.
//!
//! # Nothing else
//!
//! [`allowed`] is asked right before the only write and knows the live colour only:
//! the mouse's own modes, brightness and effects (`CC`, section 11) can't go out. The
//! ATC800 cooler and the C300 Glass case on the same vendor id are never opened
//! ([`NEVER_OPEN`]).
//!
//! # Identity
//!
//! Vendor id `1044` also has the WaterForce coolers (`gigabyte_waterforce`): only
//! product `7a40` on interface 3, usage page FF01, usage 01, and only when its report
//! descriptor declares feature report CD of 8 bytes, its id included (question 1).
//! Nothing is sent before.

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo, classify};
use crate::laptop_usb::{refused, report_len};
use crate::read_only::{describe, report_descriptor};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Rgb, ZoneInfo,
    ZoneLayout,
};
use hidapi::HidApi;

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "gigabyte_aorus_mouse";
const VENDOR: &str = "Gigabyte";
const VID: u16 = 0x1044;
const PID: u16 = 0x7A40;
const INTERFACE: i32 = 3;
const PAGE: u16 = 0xFF01;
const USAGE: u16 = 0x01;

/// Section 2: the mouse alone.
pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: VENDOR,
    name: "AORUS M2",
    vid: VID,
    pid: Some(PID),
    interface: Some(INTERFACE),
    usage_page: Some(PAGE),
    usage: Some(USAGE),
    collection: None,
    experimental: true,
}];

/// Ids Candela never opens, and why (section 1).
pub(crate) const NEVER_OPEN: &[(u16, u16, &str)] = &[
    (
        VID,
        0x7A42,
        "the AORUS ATC800 cooler, which has no live colours, and fans",
    ),
    (
        VID,
        0x7A30,
        "the AORUS C300 Glass case, which has no live colours and saves every change",
    ),
];

/// The live colour's report id, its first byte.
const LIVE: u8 = 0xCD;
/// The report with its id.
const LEN: usize = 8;
/// Section 8: a careful start.
const MAX_FPS: f32 = 20.0;

const NOTE: &str = "Untested. Nothing is saved on the mouse. When Candela stops, it keeps the \
    last colour, very likely until it is plugged in again.";

/// The live colour.
fn live(c: Rgb) -> [u8; LEN] {
    [LIVE, 0x00, c.r, c.g, c.b, 0x00, 0x00, 0x00]
}

/// The allow-list: the live colour of section 6, only its colour free. The own-mode
/// report CC and everything else is refused.
fn allowed(r: &[u8]) -> bool {
    r.len() == LEN && r[..2] == [LIVE, 0x00] && r[5..].iter().all(|&b| b == 0)
}

struct Mouse<I> {
    io: I,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// The colour it shows from Candela.
    shown: Option<Rgb>,
}

impl<I: HidIo> Mouse<I> {
    fn new(io: I, info: DeviceInfo) -> Self {
        Self {
            io,
            info,
            zones: vec![ZoneInfo::new("Mouse", 1, ZoneLayout::Single)],
            shown: None,
        }
    }

    /// The only write.
    fn send(&mut self, r: &[u8]) -> DeviceResult<()> {
        if !allowed(r) {
            let why = refused(r, "not a message this driver sends to this mouse");
            tracing::error!("{DRIVER}: {why}");
            return Err(DeviceError::Protocol(why));
        }
        self.io.send_feature_report(r).map_err(classify)
    }
}

impl<I: HidIo> Device for Mouse<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(MAX_FPS).with_note(NOTE)
    }

    /// Nothing to switch (section 7).
    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let &[c] = colors else {
            return Err(DeviceError::Protocol(format!(
                "expected 1 colour, got {}",
                colors.len()
            )));
        };
        if self.shown == Some(c) {
            return Ok(());
        }
        self.shown = None;
        self.send(&live(c))?;
        self.shown = Some(c);
        Ok(())
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    /// No give-back message is known (section 7).
    fn stop(&mut self) -> DeviceResult<()> {
        self.shown = None;
        Ok(())
    }
}

/// Whether Candela opens a HID interface with these ids and usage: by the real ones,
/// also when a device rule matched another device.
fn admit(vid: u16, pid: u16, interface: i32, page: u16, usage: u16) -> Result<(), String> {
    if let Some(&(v, p, what)) = NEVER_OPEN.iter().find(|&&(v, p, _)| (v, p) == (vid, pid)) {
        return Err(format!("{v:04x}:{p:04x} is {what}; Candela never opens it"));
    }
    if (vid, pid) != (VID, PID) {
        return Err(format!(
            "{vid:04x}:{pid:04x}: this driver opens the AORUS M2 mouse (1044:7a40) only"
        ));
    }
    if (interface, page, usage) != (INTERFACE, PAGE, USAGE) {
        return Err(format!(
            "{vid:04x}:{pid:04x}: only interface 3, usage page FF01, usage 01 takes the colour"
        ));
    }
    Ok(())
}

/// Whether the report descriptor declares the live colour's report: feature report
/// CD, 8 bytes with its id (question 1).
fn fits(desc: &[u8]) -> bool {
    report_len(desc, Kind::Feature, LIVE) == Some(LEN)
}

/// Opens the mouse's collection when its report descriptor fits. Nothing is sent.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_mouse(api, info, entry), Vec::new())
}

fn open_mouse(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    admit(
        info.vendor_id(),
        info.product_id(),
        info.interface_number(),
        info.usage_page(),
        info.usage(),
    )?;
    let io = hid_util::open_device(api, info)?;
    if !fits(&report_descriptor(&io)?) {
        return Err(format!(
            "{VENDOR} {}: its report descriptor doesn't declare the live colour's report \
             (feature report CD, 8 bytes); nothing was sent",
            entry.name
        ));
    }
    let found = describe(
        info,
        hid_util::device_id(DRIVER, info),
        (VENDOR, SUPPORTED[0].name),
        DeviceKind::Mouse,
        DRIVER,
    );
    Ok(Box::new(Mouse::new(io, found)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::laptop_usb::tests::{descriptor, packet};
    use crate::read_only::testing::test_info;

    fn mouse() -> (MockIo, Mouse<MockIo>) {
        let io = MockIo::new();
        (io.clone(), Mouse::new(io, test_info(DRIVER)))
    }

    /// Section 13.
    #[test]
    fn golden_packets() {
        let (io, mut d) = mouse();
        d.start().unwrap();
        assert!(io.features().is_empty(), "nothing to switch");
        d.write_frame(&[Rgb::new(0x80, 0, 0)]).unwrap();
        d.write_frame(&[Rgb::BLACK]).unwrap();
        assert_eq!(
            io.features(),
            [packet("CD 00 80 00 00 00 00 00", 8), packet("CD 00 00 00 00 00 00 00", 8)]
        );
        // The same colour again goes out only after it was forgotten.
        d.write_frame(&[Rgb::BLACK]).unwrap();
        assert_eq!(io.features().len(), 2);
        d.forget_shown();
        d.write_frame(&[Rgb::BLACK]).unwrap();
        assert_eq!(io.features().len(), 3);
        io.clear();
        d.stop().unwrap();
        assert!(io.features().is_empty() && io.writes().is_empty());
        assert!(d.write_frame(&[Rgb::BLACK; 2]).is_err());
        assert_eq!(d.capabilities().notes, [NOTE]);
    }

    /// Section 11: the own-mode report and everything else.
    #[test]
    fn nothing_else_can_go_out() {
        let (io, mut d) = mouse();
        for id in 0..=255u8 {
            for len in [1, 7, 8, 9, 65] {
                let mut r = vec![0u8; len];
                r[0] = id;
                assert_eq!(d.send(&r).is_ok(), id == LIVE && len == LEN, "{id:02X} {len}");
            }
        }
        io.clear();
        for hex in [
            "CC 01 64 FF 00 00 00 00",
            "CC 02 32 00 FF 00 10 00",
            "CD 01 80 00 00 00 00 00",
            "CD 00 80 00 00 01 00 00",
            "CD 00 80 00 00 00 00 01",
        ] {
            assert!(d.send(&packet(hex, 8)).is_err(), "{hex}");
        }
        assert!(io.features().is_empty() && io.writes().is_empty());
    }

    #[test]
    fn the_report_descriptor_must_declare_report_cd() {
        assert!(fits(&descriptor(Kind::Feature, Some(LIVE), 7)));
        assert!(!fits(&descriptor(Kind::Feature, None, 7)), "no report ids");
        assert!(!fits(&descriptor(Kind::Feature, Some(LIVE), 8)), "another length");
        assert!(!fits(&descriptor(Kind::Output, Some(LIVE), 7)), "not a feature report");
        assert!(!fits(&descriptor(Kind::Feature, Some(0xCC), 7)));
    }

    /// The mouse and the WaterForce coolers share the vendor id: neither driver takes
    /// the other's device.
    #[test]
    fn the_mouse_and_the_waterforce_coolers_stay_apart() {
        let matcher = crate::Matcher::new(&[]);
        let driver = |pid, number, page, usage| {
            let i = crate::Interface::new(VID, pid, number, page, usage, "/dev/hidraw1");
            matcher.find(&i).map(|m| m.entry.driver)
        };
        assert_eq!(driver(PID, 3, PAGE, USAGE), Some(DRIVER));
        for (number, page) in [(0, 0xFF00), (3, 0xFF00), (3, 0xFF01), (1, 0x0001)] {
            assert_eq!(
                driver(0x7A4D, number, page, 1),
                Some(crate::gigabyte_waterforce::DRIVER)
            );
        }
        // The mouse's other interfaces are nobody's.
        assert_eq!(driver(PID, 0, 0x0001, 0x02), None);
        assert_eq!(driver(PID, 3, 0xFF00, USAGE), None);
        for e in crate::gigabyte_waterforce::SUPPORTED {
            assert_eq!((e.vid, e.pid), (VID, Some(0x7A4D)));
        }
        assert!(admit(VID, 0x7A4D, 3, PAGE, USAGE).is_err());
        assert!(admit(VID, PID, 3, PAGE, USAGE).is_ok());
        assert!(admit(VID, PID, 2, PAGE, USAGE).is_err());
        assert!(admit(VID, PID, 3, 0xFF00, USAGE).is_err());
        assert!(admit(VID, PID, 3, PAGE, 0x02).is_err());
        assert!(admit(0x0414, PID, 3, PAGE, USAGE).is_err());
    }

    #[test]
    fn the_cooler_and_the_case_are_never_opened() {
        let matcher = crate::Matcher::new(&[]);
        for &(vid, pid, _) in NEVER_OPEN {
            let why = admit(vid, pid, 3, PAGE, USAGE).unwrap_err();
            assert!(why.contains("never opens it"), "{why}");
            for (number, page) in [(0, 0xFF00), (3, PAGE), (1, 0x0001)] {
                let i = crate::Interface::new(vid, pid, number, page, 1, "/dev/hidraw1");
                assert!(matcher.find(&i).is_none(), "{pid:04x}");
            }
        }
        // The AORUS 17X's second light has the ATC800's product id under another
        // vendor id: not this driver's either.
        assert!(admit(0x0414, 0x7A42, 3, PAGE, USAGE).is_err());
    }
}
