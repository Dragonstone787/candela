//! The light of Logitech's X56, formerly Saitek's: one colour on the stick, one on
//! the throttle.
//!
//! **Experimental.** Nobody has run it on a real X56 yet. Built from
//! `docs/protocols/logitech-x56.md` (section numbers in comments are its) and
//! Candela's own code alone.
//!
//! The protocol in short: feature report 09 of interface 2, 64 bytes. `09 00 02 64`
//! is full brightness, `09 00 03` and three bytes are the colour. The brightness goes
//! out once, before the first colour; the colour whenever it changes, with at least
//! 50 ms between two reports.
//!
//! The quirks:
//!
//! - Report 01 saves the lighting for good. Only the two messages above pass
//!   [`allowed`]: no save, no mode, no read.
//! - It is a game controller. The interface is opened shared, so games keep it, and
//!   nothing is ever read from it: the answers to the lighting's reads would come
//!   among the axes and buttons (section 10). So the owner's colour isn't known and
//!   can't be put back.
//! - Nothing goes out at stop, as no command hands the light back (section 7). It
//!   keeps the last colour, very likely until it is plugged in again (question 1).
//! - Whether the colour shows without the brightness before each one is question 4.

use crate::SupportedDevice;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo, classify};
use crate::laptop_usb::{self, open_lighting, refused, report_len};
use crate::read_only::describe;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb, ZoneInfo,
    ZoneLayout,
};
use hidapi::HidApi;
use std::time::{Duration, Instant};

pub const DRIVER: &str = "logitech_x56";

const INTERFACE: i32 = 2;
const PAGE: u16 = 0xFF00;

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Logitech / Saitek",
        name,
        vid: 0x0738,
        pid: Some(pid),
        interface: Some(INTERFACE),
        usage_page: Some(PAGE),
        // 1 or 3: `open` finds the one that takes the report.
        usage: None,
        collection: None,
        experimental: true,
    }
}

pub const SUPPORTED: &[SupportedDevice] =
    &[entry(0x2221, "X56 stick"), entry(0xA221, "X56 throttle")];

const REPORT_ID: u8 = 0x09;
/// The report's length with its id (section 4).
const LEN: usize = 64;

/// At least this long between two reports: 20 a second at most (section 8).
const GAP: Duration = Duration::from_millis(50);
const MAX_FPS: f32 = 20.0;

fn setting(what: u8, value: [u8; 3]) -> [u8; LEN] {
    let mut r = [0; LEN];
    r[0] = REPORT_ID;
    r[2] = what;
    r[3..6].copy_from_slice(&value);
    r
}

fn full_brightness() -> [u8; LEN] {
    setting(0x02, [0x64, 0, 0])
}

fn colour(c: Rgb) -> [u8; LEN] {
    setting(0x03, [c.r, c.g, c.b])
}

/// The allow-list (sections 6 and 11): full brightness, and the colour.
fn allowed(report: &[u8]) -> bool {
    report.len() == LEN
        && match report {
            [REPORT_ID, 0x00, 0x02, 0x64, rest @ ..]
            | [REPORT_ID, 0x00, 0x03, _, _, _, rest @ ..] => rest.iter().all(|&b| b == 0),
            _ => false,
        }
}

struct X56<I> {
    io: I,
    info: DeviceInfo,
    zones: [ZoneInfo; 1],
    /// The colour it shows at full brightness; `None`: neither is sure.
    shown: Option<Rgb>,
    /// When the last report went out.
    sent: Option<Instant>,
}

impl<I: HidIo> X56<I> {
    fn new(io: I, info: DeviceInfo) -> Self {
        Self {
            io,
            info,
            zones: [ZoneInfo::new("Light", 1, ZoneLayout::Single)],
            shown: None,
            sent: None,
        }
    }

    /// The only write.
    fn send(&mut self, report: &[u8]) -> DeviceResult<()> {
        if !allowed(report) {
            let why = refused(report, "neither the brightness nor the colour");
            tracing::error!("{}: {why}", self.info.name);
            return Err(DeviceError::Protocol(why));
        }
        if let Some(last) = self.sent {
            std::thread::sleep(GAP.saturating_sub(last.elapsed()));
        }
        let r = self.io.send_feature_report(report).map_err(classify);
        self.sent = Some(Instant::now());
        r
    }
}

impl<I: HidIo> Device for X56<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(MAX_FPS)
            .with_note("Untested. Candela never reads the axes and buttons.")
            .with_note("Keeps the last colour when Candela stops.")
    }

    /// Nothing goes out before there is a colour.
    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let &[c] = colors else {
            return Err(DeviceError::Protocol(
                "a frame of the wrong length for one light".into(),
            ));
        };
        if self.shown == Some(c) {
            return Ok(());
        }
        // Taken: if a report fails, both go out again with the next frame.
        if self.shown.take().is_none() {
            self.send(&full_brightness())?;
        }
        self.send(&colour(c))?;
        self.shown = Some(c);
        Ok(())
    }

    /// Only changes go out (section 8).
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.shown = None;
        Ok(())
    }
}

/// The collections that may be the lighting (section 2).
fn lighting(interface: i32, usage_page: u16, usage: u16) -> bool {
    (interface, usage_page) == (INTERFACE, PAGE) && matches!(usage, 1 | 3)
}

fn may(i: &hidapi::DeviceInfo) -> bool {
    lighting(i.interface_number(), i.usage_page(), i.usage())
}

fn takes_report(descriptor: &[u8]) -> Result<(), String> {
    match report_len(descriptor, Kind::Feature, REPORT_ID) {
        Some(_) => Ok(()),
        None => Err("it has no feature report 09".into()),
    }
}

/// The collection a device of this driver is named after, its id in the settings,
/// when detection matched `info`: the one [`open`] opens
/// ([`crate::laptop_usb::named_after`]), so a device that couldn't be opened is
/// known by the id it has when it is.
pub(crate) fn named_after(api: &HidApi, info: &hidapi::DeviceInfo) -> hidapi::DeviceInfo {
    laptop_usb::named_after(api, info, may, takes_report)
}

/// Opens the lighting of the stick or the throttle; sends nothing.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let (io, found, ()) = open_lighting(api, info, may, takes_report)?;
    let id = hid_util::device_id(DRIVER, &found);
    let name = ("Logitech", entry.name);
    let info = DeviceInfo {
        // The service goes by this for the programs that set a device's lighting, and
        // that is only the X56's own (section 12), not Logitech's others.
        vendor: "Saitek".into(),
        ..describe(&found, id, name, DeviceKind::Controller, DRIVER)
    };
    Ok(Box::new(X56::new(io, info)))
}

/// Against the golden packets of section 13 and the forbidden list of section 11.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::laptop_usb::tests::descriptor;
    use crate::read_only::testing::{packet, test_info};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    const BRIGHT: &str = "09 00 02 64";
    const RED: Rgb = Rgb::new(255, 0, 0);
    const TINT: Rgb = Rgb::new(0x12, 0x34, 0x56);

    /// A [`MockIo`] that notes when each report came, fails while `broken`, and
    /// stops the test at anything but a feature report going out.
    #[derive(Clone, Default)]
    struct Stick {
        mock: MockIo,
        came: Arc<Mutex<Vec<Instant>>>,
        broken: Arc<AtomicBool>,
    }

    impl HidIo for Stick {
        fn write(&mut self, _: &[u8]) -> DeviceResult<usize> {
            panic!("an output report")
        }
        fn read_timeout(&mut self, _: &mut [u8], _: i32) -> DeviceResult<usize> {
            panic!("the axes and buttons were read")
        }
        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            self.came.lock().unwrap().push(Instant::now());
            if self.broken.load(Ordering::Relaxed) {
                return Err(DeviceError::Io("no answer".into()));
            }
            self.mock.send_feature_report(data)
        }
        fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
            panic!("a feature report was read")
        }
        fn get_input_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
            panic!("an input report was asked for")
        }
        fn send_output_report(&mut self, _: &[u8]) -> DeviceResult<()> {
            panic!("an output report")
        }
    }

    fn stick() -> (Stick, X56<Stick>) {
        let io = Stick::default();
        (io.clone(), X56::new(io, test_info(DRIVER)))
    }

    fn sent(io: &Stick) -> Vec<Vec<u8>> {
        let out = io.mock.features();
        io.mock.clear();
        out
    }

    #[test]
    fn a_session_matches_the_golden_packets() {
        let (io, mut d) = stick();
        d.start().unwrap();
        assert!(sent(&io).is_empty(), "nothing at start");
        d.write_frame(&[RED]).unwrap();
        assert_eq!(
            sent(&io),
            [packet(BRIGHT, 64), packet("09 00 03 FF 00 00", 64)]
        );
        // The same colour sends nothing, a new one only itself.
        d.write_frame(&[RED]).unwrap();
        assert!(sent(&io).is_empty());
        d.write_frame(&[TINT]).unwrap();
        d.write_frame(&[Rgb::BLACK]).unwrap();
        assert_eq!(
            sent(&io),
            [packet("09 00 03 12 34 56", 64), packet("09 00 03", 64)]
        );
        d.stop().unwrap();
        assert!(sent(&io).is_empty(), "nothing at stop");
        // Started again (after a sleep, say) it may have lost both.
        d.start().unwrap();
        d.write_frame(&[Rgb::BLACK]).unwrap();
        assert_eq!(sent(&io), [packet(BRIGHT, 64), packet("09 00 03", 64)]);
        assert!(d.write_frame(&[]).is_err() && d.write_frame(&[RED; 2]).is_err());
        assert!(sent(&io).is_empty());
    }

    #[test]
    fn at_most_twenty_reports_a_second_go_out() {
        let (io, mut d) = stick();
        assert_eq!(d.capabilities().output.max_fps(), Some(20.0));
        assert_eq!(d.resend(), Resend::NEVER);
        for i in 0..5 {
            d.write_frame(&[Rgb::new(i, 0, 0)]).unwrap();
        }
        io.broken.store(true, Ordering::Relaxed);
        assert!(d.write_frame(&[RED]).is_err());
        io.broken.store(false, Ordering::Relaxed);
        d.write_frame(&[RED]).unwrap();
        let came = io.came.lock().unwrap();
        assert_eq!(came.len(), 9, "failed ones count too");
        assert!(came.windows(2).all(|w| w[1] - w[0] >= GAP));
    }

    #[test]
    fn after_an_error_both_go_out_again() {
        let (io, mut d) = stick();
        d.write_frame(&[RED]).unwrap();
        sent(&io);
        io.broken.store(true, Ordering::Relaxed);
        assert!(d.write_frame(&[TINT]).is_err());
        io.broken.store(false, Ordering::Relaxed);
        // Also for the colour it showed before: the new one may have got through.
        d.write_frame(&[RED]).unwrap();
        assert_eq!(
            sent(&io),
            [packet(BRIGHT, 64), packet("09 00 03 FF 00 00", 64)]
        );
    }

    #[test]
    fn nothing_but_brightness_and_colour_can_go_out() {
        assert!(allowed(&full_brightness()) && allowed(&colour(TINT)));
        // Section 11's rows, both reads and a brightness Candela never sets.
        for row in [
            "01 01",
            "01",
            "09 00 01",
            "09 00 01 01",
            "09 01 02 64",
            "09 01 03 FF 00 00",
            "08",
            "09 02 02",
            "09 02 03",
            "09 00 02 63",
        ] {
            assert!(!allowed(&packet(row, 64)), "{row}");
        }
        // Every report id with every second byte.
        for id in 0..=255u8 {
            for op in 0..=255u8 {
                for head in [[id, op, 0x02, 0x64], [id, op, 0x03, 0xFF]] {
                    let mut r = [0; LEN];
                    r[..4].copy_from_slice(&head);
                    assert_eq!(allowed(&r), (id, op) == (0x09, 0x00), "{head:02x?}");
                }
            }
        }
        // Any other byte changed, but for the colour's own.
        for (good, free) in [(full_brightness(), 0..0), (colour(TINT), 3..6)] {
            for at in 0..LEN {
                for b in (0..=255u8).filter(|&b| b != good[at]) {
                    let mut r = good;
                    r[at] = b;
                    // (The brightness with 03 for its 02 is a colour.)
                    let fine = free.contains(&at) || (at, b) == (2, 0x03);
                    assert_eq!(allowed(&r), fine, "byte {at} = {b:02x}");
                }
            }
            assert!(!allowed(&good[..LEN - 1]) && !allowed(&[&good[..], &[0]].concat()));
        }
        assert!(!allowed(&[]));
        // And the driver asks: refused before the device sees it.
        let (io, mut d) = stick();
        assert!(d.send(&packet("01 01", 64)).is_err());
        assert!(io.came.lock().unwrap().is_empty());
    }

    #[test]
    fn only_the_lighting_collection_is_opened() {
        let ids: Vec<_> = SUPPORTED.iter().map(|e| (e.vid, e.pid)).collect();
        assert_eq!(ids, [(0x0738, Some(0x2221)), (0x0738, Some(0xA221))]);
        for e in SUPPORTED {
            assert_eq!((e.interface, e.usage_page), (Some(2), Some(0xFF00)));
            assert!(e.experimental);
        }
        assert!(lighting(2, 0xFF00, 1) && lighting(2, 0xFF00, 3));
        // The stick itself, another usage, the maker's interface.
        assert!(!lighting(2, 0x0001, 4) && !lighting(2, 0xFF00, 2) && !lighting(1, 0xFF00, 1));
        // Of the two, the one that has the report.
        assert!(takes_report(&descriptor(Kind::Feature, Some(9), 63)).is_ok());
        assert!(takes_report(&descriptor(Kind::Feature, Some(1), 63)).is_err());
        assert!(takes_report(&descriptor(Kind::Input, Some(9), 63)).is_err());
    }

    /// The X56 is named after the collection `open` opens, its id in the settings: on
    /// Windows, which lists each collection of interface 2 on its own, the one with
    /// report 09 (the second here), not the first that detection matched; on Linux
    /// the interface's node, which both share. Detection gives the settings that
    /// collection's ids (`crate::NAMED_AFTER`).
    #[test]
    fn the_stick_is_named_after_the_collection_with_the_report() {
        use crate::laptop_usb::tests::{Listed, matched_and_named};
        let fits = descriptor(Kind::Feature, Some(REPORT_ID), 63);
        let other = descriptor(Kind::Feature, Some(0x08), 63);
        let lit = |l: &Listed| lighting(l.iface, l.page, l.usage);
        let windows = [
            Listed { iface: 2, page: PAGE, usage: 1, path: r"\\?\hid#vid_0738&pid_2221&mi_02&col01#8&2f3a1b&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}", desc: other.clone() },
            Listed { iface: 2, page: PAGE, usage: 3, path: r"\\?\hid#vid_0738&pid_2221&mi_02&col02#8&2f3a1b&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}", desc: fits.clone() },
        ];
        assert_eq!(matched_and_named(DRIVER, (0x0738, 0x2221), &windows, lit, takes_report), (0, 1));
        let whole = [other, fits].concat();
        let linux = [
            Listed { iface: 2, page: PAGE, usage: 1, path: "/dev/hidraw5", desc: whole.clone() },
            Listed { iface: 2, page: PAGE, usage: 3, path: "/dev/hidraw5", desc: whole },
        ];
        let (matched, named) = matched_and_named(DRIVER, (0x0738, 0x2221), &linux, lit, takes_report);
        assert_eq!(linux[matched].path, linux[named].path);
    }
}
