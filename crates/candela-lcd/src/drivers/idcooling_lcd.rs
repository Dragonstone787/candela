//! The 240×240 screen of ID-COOLING's FX240 LCD and FX360 LCD coolers
//! (`2000:3000`). Live pictures only; nothing is stored on the cooler.
//!
//! **Experimental**, untested on real hardware. Built from
//! `docs/protocols/id-cooling-lcd.md` alone.
//!
//! - **Messages** go out as HID output reports of 1024 bytes without a report id. A
//!   longer message is cut into pieces, the last one padded. The screen never answers.
//! - **Pictures** are JPEGs behind a 32-byte header with the length, high byte first.
//!   The screen forgets them, so a still one goes out again once a second.
//! - **`2000:3000` isn't a registered id**, so another product may have it. The screen is
//!   opened only with its own product text and its report size, both read, never asked
//!   for with a message.
//! - **Brightness is done in the picture:** whether the screen keeps its own setting is
//!   open (question 1 of the description), so that command is never sent.
//!
//! [`check`] lets out the wake command, "screen off" and whole pictures, nothing else.

use super::SupportedLcd;
use super::picture_screen::{PictureLink, PictureScreen, Traits};
use super::thermalright_screens::{Painter, Panel, Pixels};
use crate::clock::{Clock, SystemClock};
use crate::device::{LcdDevice, LcdInfo, LcdShape};
use crate::frame::Frame;
use crate::transport::HidIo;
use crate::transport::hid::{find_again, open_with_reports, stable_id};
use candela_core::{DeviceError, DeviceResult};
use std::sync::Arc;
use std::time::Duration;

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "idcooling_lcd";

const HOLDERS: &str = "ID-COOLING's own program may hold the screen; quit it and retry";
/// The only product text the screen is known with, maker and product in one.
const PRODUCT: &str = "CMX Systems HOTSPOTEKUSB HID DEMO";

/// One output report, without the HID layer's zero byte.
const PIECE: usize = 1024;
/// Between two pieces of one message.
const PIECE_GAP: Duration = Duration::from_millis(3);

const WAKE: [u8; 11] = *b"CRT\0\0DIS\0\0\x01";
const DARK: [u8; 11] = *b"CRT\0\0HAN\0\0\x01";
const DRAW: [u8; 10] = *b"CRT\0\0DRA\0\0";
const HEAD: usize = 32;
const PICTURE_MARK: u8 = 0xB1;
/// The header's length field has two bytes and counts the header.
const JPEG_MAX: usize = 0xFFFF - HEAD;

const PANEL: Panel = Panel::new("", (240, 240), Pixels::Jpeg { limit: JPEG_MAX }, 0);

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedLcd] = &[SupportedLcd {
    driver: DRIVER,
    vendor: "ID-COOLING",
    name: "FX240 LCD, FX360 LCD",
    vid: 0x2000,
    pid: 0x3000,
    hid_interface: None,
    usb_bulk: false,
    experimental: true,
}];

const TRAITS: Traits = Traits {
    max_fps: 30.0,
    default_fps: 10.0,
    repeat: Duration::from_millis(750),
    tick: Duration::from_millis(250),
    has_device_mode: true,
    can_turn_off: true,
    stops_readings: false,
    notes: &["Quit ID-COOLING's own program first: it draws on the same screen."],
};

fn picture(jpeg: &[u8]) -> DeviceResult<Vec<u8>> {
    let len = u16::try_from(HEAD + jpeg.len())
        .map_err(|_| DeviceError::Protocol(format!("a JPEG of {} bytes", jpeg.len())))?;
    let mut m = vec![0; HEAD];
    m[..10].copy_from_slice(&DRAW);
    m[10..12].copy_from_slice(&len.to_be_bytes());
    m[12] = PICTURE_MARK;
    m.extend_from_slice(jpeg);
    Ok(m)
}

/// The allow-list: the two commands, and whole pictures of this screen.
fn check(message: &[u8]) -> Result<(), String> {
    if message == WAKE || message == DARK {
        return Ok(());
    }
    let jpeg = message.get(HEAD..).ok_or("not a command Candela knows")?;
    if picture(jpeg).ok().as_deref() != Some(message) {
        return Err("not a picture's header".into());
    }
    PANEL.check_payload(jpeg)
}

type Opener = Box<dyn FnMut() -> DeviceResult<Box<dyn HidIo>> + Send>;

/// The way to one screen.
struct Link {
    opener: Opener,
    clock: Arc<dyn Clock>,
    hid: Option<Box<dyn HidIo>>,
}

impl Link {
    fn send(&mut self, message: &[u8]) -> DeviceResult<()> {
        check(message).map_err(|why| {
            DeviceError::Protocol(format!(
                "refusing to send {:02x?}: {why}",
                &message[..message.len().min(12)]
            ))
        })?;
        let hid = self.hid.as_mut().ok_or(DeviceError::Disconnected)?;
        for (i, piece) in message.chunks(PIECE).enumerate() {
            if i > 0 {
                self.clock.sleep(PIECE_GAP);
            }
            let mut report = [0; 1 + PIECE];
            report[1..=piece.len()].copy_from_slice(piece);
            if let Err(e) = hid.write(&report) {
                // The rest of the message would be missing: opened afresh.
                tracing::warn!("a write to the FX LCD failed ({e})");
                return Err(DeviceError::Disconnected);
            }
        }
        Ok(())
    }
}

impl PictureLink for Link {
    fn open(&mut self) -> DeviceResult<()> {
        self.close();
        self.hid = Some((self.opener)()?);
        Ok(())
    }

    fn begin(&mut self) -> DeviceResult<()> {
        // ID-COOLING's program leaves the screen off when it quits.
        self.send(&WAKE)
    }

    fn show(&mut self, payload: &[u8]) -> DeviceResult<()> {
        self.send(&picture(payload)?)
    }

    fn end(&mut self, dark: bool) -> DeviceResult<()> {
        // Without pictures the screen shows its own again, but not while it is off.
        if dark { self.send(&WAKE) } else { Ok(()) }
    }

    fn darken(&mut self) -> DeviceResult<()> {
        let black = Frame::solid(PANEL.width, PANEL.height, [0, 0, 0]);
        self.show(&Painter::new(PANEL).payload(&black)?)?;
        self.send(&DARK)
    }

    fn close(&mut self) {
        self.hid = None;
    }
}

/// Whether maker and product text are the screen's: some systems give them apart.
fn is_the_screen(maker: Option<&str>, product: Option<&str>) -> bool {
    let product = product.unwrap_or("").trim();
    product == PRODUCT || format!("{} {product}", maker.unwrap_or("").trim()) == PRODUCT
}

/// Whether this HID interface is the screen's, by its product text.
pub fn admits(info: &hidapi::DeviceInfo) -> bool {
    is_the_screen(info.manufacturer_string(), info.product_string())
}

/// Lists a matched screen; it is opened when it is started.
pub fn open(
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    if !admits(info) {
        return Err(DeviceError::Unsupported(
            "another product with the FX LCD's USB id".into(),
        ));
    }
    let id = stable_id(DRIVER, info);
    let wanted = id.clone();
    let opener = move || {
        let (api, found) =
            find_again(|d| entry.matches_hid(d) && admits(d) && stable_id(DRIVER, d) == wanted)?;
        let io = open_with_reports(&api, &found, HOLDERS, PIECE as u32, None)?;
        Ok(Box::new(io) as Box<dyn HidIo>)
    };
    let lcd = LcdInfo {
        id,
        name: entry.name.into(),
        vendor: entry.vendor.into(),
        driver: DRIVER.into(),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::to_string)
            .filter(|s| !s.trim().is_empty()),
        firmware: None,
        width: 0,
        height: 0,
        shape: LcdShape::Rectangle,
    };
    let clock = Arc::new(SystemClock);
    let link = Link {
        opener: Box::new(opener),
        clock: clock.clone(),
        hid: None,
    };
    Ok(Box::new(PictureScreen::new(
        lcd,
        link,
        Painter::new(PANEL),
        TRAITS,
        clock,
    )))
}

#[cfg(test)]
mod tests {
    use super::super::picture_screen::{padded, test_info};
    use super::*;
    use crate::device::LcdMode;
    use crate::encode::jpeg_info;
    use crate::transport::mock::{Fail, MockBus};

    fn started(bus: &MockBus) -> PictureScreen<Link> {
        let opened = bus.clone();
        let link = Link {
            opener: Box::new(move || Ok(Box::new(opened.hid()) as Box<dyn HidIo>)),
            clock: bus.clock(),
            hid: None,
        };
        let info = test_info(DRIVER);
        let mut d = PictureScreen::new(info, link, Painter::new(PANEL), TRAITS, bus.clock());
        d.start().unwrap();
        d
    }

    /// A golden packet as it goes out: behind the HID layer's zero, padded.
    fn sent(text: &str) -> Vec<u8> {
        padded(&format!("00 {text}"), 1025)
    }

    const WAKE_SENT: &str = "43 52 54 00 00 44 49 53 00 00 01";
    const DARK_SENT: &str = "43 52 54 00 00 48 41 4E 00 00 01";

    fn frame() -> Frame {
        Frame::solid(240, 240, [200, 40, 90])
    }

    /// Puts the JPEG of a picture's reports together again.
    fn jpeg_of(reports: &[Vec<u8>]) -> Vec<u8> {
        let all: Vec<u8> = reports.iter().flat_map(|r| r[1..].to_vec()).collect();
        let len = usize::from(u16::from_be_bytes([all[10], all[11]]));
        assert_eq!(all.len(), len.next_multiple_of(1024));
        assert!(all[len..].iter().all(|&b| b == 0));
        all[HEAD..len].to_vec()
    }

    #[test]
    fn messages_match_the_golden_packets() {
        let m = picture(&[0x5A; 2000]).unwrap();
        assert_eq!(m.len(), 2032);
        let mut head = padded("43 52 54 00 00 44 52 41 00 00 07 F0 B1", 32);
        head.resize(2032, 0x5A);
        assert_eq!(m, head);
        assert!(picture(&vec![0; 65_503]).is_ok());
        assert!(picture(&vec![0; 65_504]).is_err());
        assert!(check(&m).is_err(), "not a JPEG");
    }

    #[test]
    fn a_session_wakes_shows_darkens_and_hands_back() {
        let bus = MockBus::new();
        let mut d = started(&bus);
        assert!(bus.hid_writes().is_empty());
        d.show_frame(&frame()).unwrap();
        let w = bus.hid_writes();
        assert_eq!(w[0], sent(WAKE_SENT));
        assert!(w.iter().all(|r| r.len() == 1025 && r[0] == 0));
        let info = jpeg_info(&jpeg_of(&w[1..])).unwrap();
        assert_eq!((info.width, info.height), (240, 240));
        assert!(info.baseline);
        assert_eq!(bus.sleeps(), vec![PIECE_GAP; w.len() - 2]);
        // Off: a black picture, then the command, and no more pictures.
        bus.clear_events();
        d.set_mode(&LcdMode::Off).unwrap();
        let w = bus.hid_writes();
        assert_eq!(w.last().unwrap(), &sent(DARK_SENT));
        assert!(jpeg_info(&jpeg_of(&w[..w.len() - 1])).is_some());
        bus.clear_events();
        bus.clock().sleep(Duration::from_secs(5));
        d.keepalive().unwrap();
        assert!(bus.hid_writes().is_empty());
        // Back on.
        d.show_frame(&frame()).unwrap();
        assert_eq!(bus.hid_writes()[0], sent(WAKE_SENT));
        // Its own picture comes back by itself, after "off" once it is awake.
        bus.clear_events();
        d.set_mode(&LcdMode::Device).unwrap();
        assert!(bus.hid_writes().is_empty());
        d.set_mode(&LcdMode::Off).unwrap();
        bus.clear_events();
        d.stop().unwrap();
        assert_eq!(bus.hid_writes(), [sent(WAKE_SENT)]);
    }

    #[test]
    fn a_still_picture_goes_out_once_a_second() {
        let bus = MockBus::new();
        let mut d = started(&bus);
        d.show_frame(&frame()).unwrap();
        let one = bus.hid_writes()[1..].to_vec();
        bus.clear_events();
        for _ in 0..4 {
            bus.clock().sleep(Duration::from_millis(250));
            d.keepalive().unwrap();
        }
        assert_eq!(bus.hid_writes(), one);
    }

    #[test]
    fn a_failed_write_ends_the_connection() {
        let bus = MockBus::new();
        let mut d = started(&bus);
        d.set_mode(&LcdMode::Live).unwrap();
        for fail in [Fail::Timeout, Fail::Stall, Fail::Disconnected] {
            bus.clear_events();
            bus.fail_hid_writes(1, fail);
            let r = d.show_frame(&frame());
            assert!(matches!(r, Err(DeviceError::Disconnected)));
            assert_eq!(bus.hid_writes().len(), 1, "the rest isn't sent");
        }
    }

    #[test]
    fn only_the_product_with_its_text_is_opened() {
        assert!(is_the_screen(None, Some(PRODUCT)));
        assert!(is_the_screen(Some("maker"), Some(PRODUCT)));
        assert!(is_the_screen(
            Some("CMX Systems"),
            Some("HOTSPOTEKUSB HID DEMO")
        ));
        for (maker, product) in [
            (None, None),
            (None, Some("HOTSPOTEKUSB HID DEMO")),
            (Some("CMX Systems"), Some("HID DEMO")),
            (Some("CMX Systems"), None),
        ] {
            assert!(!is_the_screen(maker, product), "{maker:?} {product:?}");
        }
    }

    #[test]
    fn nothing_but_the_two_commands_and_pictures_passes() {
        let bus = MockBus::new();
        let mut d = started(&bus);
        let jpeg = d.painter().payload(&frame()).unwrap();
        let link = d.link();
        // Every other name of three letters, with and without padding.
        for a in b'A'..=b'Z' {
            for b in b'A'..=b'Z' {
                for c in b'A'..=b'Z' {
                    let mut m = WAKE;
                    m[5..8].copy_from_slice(&[a, b, c]);
                    let ok = m == WAKE || m == DARK;
                    assert_eq!(check(&m).is_ok(), ok, "{a} {b} {c}");
                }
            }
        }
        // Golden packet 2, the brightness.
        let mut refuse = |m: &[u8]| assert!(link.send(m).is_err());
        let light = padded("43 52 54 00 00 4C 49 47 00 00 3C", 11);
        refuse(&light);
        refuse(&padded("43 52 54 00 00 4C 49 47 00 00 3C", 1024));
        for value in [0, 2, 0xFF] {
            let mut m = WAKE;
            m[10] = value;
            refuse(&m);
        }
        refuse(&[]);
        // A picture with any header byte changed, cut short or followed by more.
        let good = picture(&jpeg).unwrap();
        assert_eq!(check(&good), Ok(()));
        for at in 0..HEAD {
            let mut m = good.clone();
            m[at] ^= 1;
            refuse(&m);
        }
        refuse(&good[..good.len() - 1]);
        refuse(&[&good[..], &WAKE].concat());
        assert!(bus.hid_writes().is_empty(), "nothing went out");
    }
}
