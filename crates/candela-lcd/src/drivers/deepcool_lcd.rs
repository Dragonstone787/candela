//! DeepCool's picture screens on raw USB: the LT360 VISION (`3633:002E`, 480×854),
//! the SPARTACUS 360 and 420 (`3633:0027`, 480×480, round) and the LM240 and LM360
//! (`3633:0026`, 320×240). Live pictures only; nothing is stored on the cooler.
//!
//! **Experimental**, untested on real hardware. Built from
//! `docs/protocols/deepcool-lcd.md` alone.
//!
//! Protocol, on the vendor interface 0; the screens never answer:
//! - **LT360 VISION and SPARTACUS:** a 46-byte message on endpoint 04 starts and ends
//!   the pictures. A picture is a JPEG cut into 512-byte packets on endpoint 02: one
//!   with its length, sum and packet count, the data, and an end mark.
//! - **LM240 and LM360:** a header of 13 bytes and the pixels, on endpoint 01.
//! - The screens go back to their own picture, or dark, some time after the last one
//!   (the SPARTACUS after about 15 s), so a still picture goes out again within 5 s.
//!
//! The SPARTACUS keeps its rotation and brightness settings for good, so Candela never
//! sends them: both are done in the picture. The [`Wire::check`] lets nothing else out
//! than the two control messages and whole pictures of this screen.
//!
//! Left alone: the SPARTACUS's fan and light controller (`3633:002D`), the MYSTIQUE
//! (`0009`, which stores its pictures), and four screens whose size nobody states
//! (`0030`, `0031`, `0032`, `0036`). On Windows the screens open only if the interface
//! has the WinUSB driver already; Candela never installs or swaps one.

use super::SupportedLcd;
use super::picture_screen::{BulkOpener, PictureLink, PictureScreen, Traits, write_whole};
use super::thermalright_screens::{Painter, Panel, Pixels};
use crate::clock::SystemClock;
use crate::device::{LcdDevice, LcdInfo, LcdShape};
use crate::transport::usb::{self, NusbBulk};
use crate::transport::{BulkIo, stable_tail};
use candela_core::{DeviceError, DeviceResult};
use std::sync::Arc;
use std::time::Duration;

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "deepcool_lcd";

const VID: u16 = 0x3633;
const HOLDERS: &str = "DeepCool's DeepCreative may hold the screen; quit it and retry";
/// USB's class number for a maker's own interface.
const VENDOR_CLASS: u8 = 0xFF;

const EP_CONTROL: u8 = 0x04;
const CONTROL_WAIT: Duration = Duration::from_secs(1);
const PICTURE_WAIT: Duration = Duration::from_secs(5);

const PACKET: usize = 512;
/// JPEG bytes in one packet, behind its mark and number.
const PIECE: usize = 505;
const FIRST: [u8; 6] = [0x53, 0x74, 0x61, 0x72, 0x74, 0x01];
const DATA: [u8; 5] = [0x74, 0x72, 0x61, 0x6E, 0x73];
const LAST: [u8; 10] = [0x44, 0x43, 0x4C, 0x64, 0x66, 0x69, 0x6E, 0x69, 0x73, 0x68];
/// In front of the 153,600 pixel bytes of an LM240 or LM360.
const SMALL_HEAD: [u8; 13] = [
    0xAA, 0x08, 0x00, 0x00, 0x01, 0x00, 0x58, 0x02, 0x00, 0x2C, 0x01, 0xBC, 0x11,
];

/// Candela's own limit: far above what pictures of these sizes need.
const JPEG: Pixels = Pixels::Jpeg { limit: 500_000 };
/// Between the 78 and 90 the maker's program uses.
const QUALITY: u8 = 85;

/// Which of the two protocols a screen speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Packets,
    Single,
}

/// One screen and its protocol.
#[derive(Clone, Copy, Debug)]
struct Wire {
    line: Line,
    panel: Panel,
    round: bool,
}

const fn entry(pid: u16, name: &'static str) -> SupportedLcd {
    SupportedLcd {
        driver: DRIVER,
        vendor: "DeepCool",
        name,
        vid: VID,
        pid,
        hid_interface: None,
        usb_bulk: true,
        experimental: true,
    }
}

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedLcd] = &[
    entry(0x002E, "LT360 VISION"),
    entry(0x0027, "SPARTACUS"),
    entry(0x0026, "LM240, LM360"),
];

fn wire(pid: u16) -> Option<Wire> {
    let (line, panel) = match pid {
        // Its pictures go out upside down.
        0x002E => (Line::Packets, Panel::new("", (480, 854), JPEG, 180)),
        0x0027 => (Line::Packets, Panel::new("", (480, 480), JPEG, 0)),
        0x0026 => (
            Line::Single,
            Panel::new("", (320, 240), Pixels::Rgb565Le, 0),
        ),
        _ => return None,
    };
    let round = pid == 0x0027;
    Some(Wire { line, panel, round })
}

fn sum(data: &[u8]) -> [u8; 2] {
    let all = data.iter().fold(0u16, |s, &b| s.wrapping_add(b.into()));
    all.to_le_bytes()
}

/// Starts the pictures, or ends them: the only two control messages there are here.
fn control(on: bool) -> [u8; 46] {
    let mut m = [0; 46];
    m[..4].copy_from_slice(&[0xAA, 0x2E, 0x05, on.into()]);
    let check = sum(&m[..44]);
    m[44..].copy_from_slice(&check);
    m
}

/// A JPEG as the packets that carry it, one after the other.
fn packets(jpeg: &[u8]) -> Vec<u8> {
    let count = jpeg.len().div_ceil(PIECE);
    let mut out = Vec::with_capacity((count + 2) * PACKET);
    let mut add = |parts: &[&[u8]]| {
        let end = out.len() + PACKET;
        parts.iter().for_each(|p| out.extend_from_slice(p));
        out.resize(end, 0);
    };
    add(&[
        &FIRST,
        &(jpeg.len() as u32).to_le_bytes(),
        &sum(jpeg),
        &(count as u16).to_le_bytes(),
    ]);
    for (i, piece) in jpeg.chunks(PIECE).enumerate() {
        add(&[&DATA, &(i as u16 + 1).to_le_bytes(), piece]);
    }
    add(&[&LAST]);
    out
}

/// The JPEG inside the packets of [`packets`], as far as they are some.
fn unpacked(message: &[u8]) -> Option<Vec<u8>> {
    let len = u32::from_le_bytes(message.get(6..10)?.try_into().ok()?) as usize;
    let data = message.len().checked_sub(2 * PACKET)?;
    let mut jpeg = Vec::with_capacity(data);
    for packet in message[PACKET..PACKET + data].chunks_exact(PACKET) {
        jpeg.extend_from_slice(&packet[PACKET - PIECE..]);
    }
    (len <= jpeg.len()).then(|| jpeg.truncate(len))?;
    Some(jpeg)
}

impl Wire {
    fn ep_pictures(&self) -> u8 {
        match self.line {
            Line::Packets => 0x02,
            Line::Single => 0x01,
        }
    }

    /// The message that shows `payload`.
    fn message(&self, payload: &[u8]) -> Vec<u8> {
        match self.line {
            // The sources differ on what follows a JPEG that fills its packets
            // exactly; a zero behind its end mark avoids the case.
            Line::Packets if payload.len().is_multiple_of(PIECE) => {
                packets(&[payload, &[0]].concat())
            }
            Line::Packets => packets(payload),
            Line::Single => [&SMALL_HEAD[..], payload].concat(),
        }
    }

    /// The allow-list: the two control messages on their endpoint, and whole pictures
    /// of this screen on the other.
    fn check(&self, endpoint: u8, message: &[u8]) -> Result<(), String> {
        if endpoint != self.ep_pictures() {
            let known = endpoint == EP_CONTROL
                && self.line == Line::Packets
                && [control(true), control(false)].iter().any(|m| m == message);
            return known
                .then_some(())
                .ok_or_else(|| "not a control message Candela knows".into());
        }
        match self.line {
            Line::Packets => {
                let jpeg = unpacked(message).ok_or("not the packets of a picture")?;
                if jpeg.is_empty() || packets(&jpeg) != message {
                    return Err("not the packets of a picture".into());
                }
                let filled = jpeg.len() % PIECE == 1 && jpeg.ends_with(&[0xFF, 0xD9, 0]);
                self.panel
                    .check_payload(&jpeg[..jpeg.len() - usize::from(filled)])
            }
            Line::Single => {
                let pixels = message
                    .strip_prefix(&SMALL_HEAD)
                    .ok_or("not a picture's header")?;
                self.panel.check_payload(pixels)
            }
        }
    }

    fn traits(&self) -> Traits {
        match self.line {
            Line::Packets => Traits {
                max_fps: 20.0,
                default_fps: 10.0,
                repeat: Duration::from_secs(4),
                tick: Duration::from_secs(1),
                has_device_mode: true,
                can_turn_off: false,
                stops_readings: false,
                notes: &[
                    "On Windows, quit DeepCool's DeepCreative first: it holds the screen.",
                    "If the picture is turned although Rotation is 0, DeepCreative stored a \
                     rotation on the cooler: correct it with Rotation.",
                ],
            },
            Line::Single => Traits {
                max_fps: 10.0,
                default_fps: 5.0,
                repeat: Duration::from_secs(4),
                tick: Duration::from_secs(1),
                has_device_mode: false,
                // It goes dark without new pictures.
                can_turn_off: true,
                stops_readings: false,
                notes: &["On Windows, quit DeepCool's DeepCreative first: it holds the screen."],
            },
        }
    }

    fn painter(&self) -> Painter {
        Painter::new(self.panel).with_quality(QUALITY)
    }
}

/// The way to one screen.
struct Link {
    wire: Wire,
    opener: BulkOpener,
    bulk: Option<Box<dyn BulkIo>>,
}

impl Link {
    fn write(&mut self, endpoint: u8, message: &[u8], timeout: Duration) -> DeviceResult<()> {
        self.wire.check(endpoint, message).map_err(|why| {
            DeviceError::Protocol(format!(
                "refusing to send {:02x?}: {why}",
                &message[..message.len().min(8)]
            ))
        })?;
        let bulk = self.bulk.as_mut().ok_or(DeviceError::Disconnected)?;
        write_whole(bulk.as_mut(), endpoint, message, timeout)
    }

    fn control(&mut self, on: bool) -> DeviceResult<()> {
        match self.wire.line {
            Line::Packets => self.write(EP_CONTROL, &control(on), CONTROL_WAIT),
            Line::Single => Ok(()),
        }
    }
}

impl PictureLink for Link {
    fn open(&mut self) -> DeviceResult<()> {
        self.close();
        self.bulk = Some((self.opener)()?);
        Ok(())
    }

    fn begin(&mut self) -> DeviceResult<()> {
        self.control(true)
    }

    fn show(&mut self, payload: &[u8]) -> DeviceResult<()> {
        let message = self.wire.message(payload);
        self.write(self.wire.ep_pictures(), &message, PICTURE_WAIT)
    }

    fn end(&mut self, _dark: bool) -> DeviceResult<()> {
        self.control(false)
    }

    fn close(&mut self) {
        self.bulk = None;
    }
}

/// Lists a matched screen; it is opened when it is started.
pub fn open(
    dev: nusb::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let wire = wire(entry.pid)
        .ok_or_else(|| DeviceError::Unsupported(format!("{:04x}:{:04x}", entry.vid, entry.pid)))?;
    let serial = dev.serial_number().map(str::to_string);
    let location = usb::location(&dev);
    let release = dev.device_version();
    let place = location.clone();
    let opener = move || {
        let dev = usb::find_at(entry.vid, entry.pid, &place)?;
        let bulk = NusbBulk::open(dev, 0, false, &[], HOLDERS)?;
        let shape = bulk.shape()?;
        let mut wanted = vec![wire.ep_pictures()];
        if wire.line == Line::Packets {
            wanted.push(EP_CONTROL);
        }
        if shape.class != VENDOR_CLASS || !wanted.iter().all(|&e| shape.has(e)) {
            return Err(DeviceError::Unsupported(format!(
                "not the USB interface Candela knows for this screen: {shape:02x?}"
            )));
        }
        Ok(Box::new(bulk) as Box<dyn BulkIo>)
    };
    let info = LcdInfo {
        id: format!(
            "{DRIVER}:{:04x}:{:04x}:{}",
            entry.vid,
            entry.pid,
            stable_tail(serial.as_deref(), &location)
        ),
        name: entry.name.into(),
        vendor: entry.vendor.into(),
        driver: DRIVER.into(),
        location,
        serial,
        firmware: (release != 0).then(|| format!("{release:04x}")),
        width: 0,
        height: 0,
        shape: if wire.round {
            LcdShape::Round
        } else {
            LcdShape::Rectangle
        },
    };
    let link = Link {
        wire,
        opener: Box::new(opener),
        bulk: None,
    };
    Ok(Box::new(PictureScreen::new(
        info,
        link,
        wire.painter(),
        wire.traits(),
        Arc::new(SystemClock),
    )))
}

#[cfg(test)]
mod tests {
    use super::super::picture_screen::{padded, test_info};
    use super::*;
    use crate::device::LcdMode;
    use crate::encode::jpeg_info;
    use crate::frame::Frame;
    use crate::transport::mock::{Fail, MockBus};
    use serde_json::json;

    fn screen(bus: &MockBus, pid: u16) -> PictureScreen<Link> {
        let wire = wire(pid).unwrap();
        let opened = bus.clone();
        let link = Link {
            wire,
            opener: Box::new(move || Ok(Box::new(opened.bulk()) as Box<dyn BulkIo>)),
            bulk: None,
        };
        let info = test_info(DRIVER);
        PictureScreen::new(info, link, wire.painter(), wire.traits(), bus.clock())
    }

    fn started(bus: &MockBus, pid: u16) -> PictureScreen<Link> {
        let mut d = screen(bus, pid);
        d.start().unwrap();
        d
    }

    fn picture(d: &PictureScreen<Link>) -> Frame {
        Frame::solid(d.info().width, d.info().height, [200, 40, 90])
    }

    #[test]
    fn messages_match_the_golden_packets() {
        // Golden packets 1 and 2.
        let mut start = padded("AA 2E 05 01", 46);
        start[44] = 0xDE;
        let mut stop = padded("AA 2E 05 00", 46);
        stop[44] = 0xDD;
        assert_eq!(control(true).to_vec(), start);
        assert_eq!(control(false).to_vec(), stop);
        // Golden packet 3.
        let m = packets(&[1; 1000]);
        assert_eq!(m.len(), 4 * 512);
        assert_eq!(
            m[..512],
            padded("53 74 61 72 74 01 E8 03 00 00 E8 03 02 00", 512)
        );
        let data = |number: u8, len: usize| {
            let mut p = padded(&format!("74 72 61 6E 73 {number:02x} 00"), 7);
            p.resize(7 + len, 1);
            p.resize(512, 0);
            p
        };
        assert_eq!(m[512..1024], data(1, 505));
        assert_eq!(m[1024..1536], data(2, 495));
        assert_eq!(m[1536..], padded("44 43 4C 64 66 69 6E 69 73 68", 512));
        assert_eq!(unpacked(&m).unwrap(), [1; 1000]);
        // Golden packet 5.
        let bus = MockBus::new();
        let mut d = started(&bus, 0x0026);
        d.show_frame(&Frame::solid(320, 240, [255, 0, 0])).unwrap();
        let mut red = padded("AA 08 00 00 01 00 58 02 00 2C 01 BC 11", 13);
        red.extend([0x00, 0xF8].repeat(76_800));
        assert_eq!(red.len(), 153_613);
        assert_eq!(bus.bulk_writes(), [(0x01, red)]);
    }

    #[test]
    fn a_session_starts_once_and_hands_the_panel_back() {
        for pid in [0x002E, 0x0027] {
            let bus = MockBus::new();
            let mut d = started(&bus, pid);
            assert!(bus.bulk_writes().is_empty());
            d.set_mode(&LcdMode::Live).unwrap();
            d.show_frame(&picture(&d)).unwrap();
            d.show_frame(&picture(&d)).unwrap();
            d.set_mode(&LcdMode::Device).unwrap();
            bus.clock().sleep(Duration::from_secs(20));
            d.keepalive().unwrap();
            d.show_frame(&picture(&d)).unwrap();
            d.stop().unwrap();
            let sent: Vec<(u8, usize)> = bus
                .bulk_writes()
                .iter()
                .map(|(e, w)| (*e, if *e == 0x04 { usize::from(w[3]) } else { 9 }))
                .collect();
            let (on, off, shown) = ((4, 1), (4, 0), (2, 9));
            assert_eq!(sent, [on, shown, shown, off, on, shown, off]);
            assert!(d.set_mode(&LcdMode::Off).is_err());
        }
        // The small ones have nothing to start or stop.
        let bus = MockBus::new();
        let mut d = started(&bus, 0x0026);
        d.show_frame(&picture(&d)).unwrap();
        d.set_mode(&LcdMode::Off).unwrap();
        bus.clock().sleep(Duration::from_secs(20));
        d.keepalive().unwrap();
        d.stop().unwrap();
        assert_eq!(bus.bulk_writes().len(), 1);
    }

    #[test]
    fn a_still_picture_goes_out_again_within_5_seconds() {
        for pid in [0x002E, 0x0027, 0x0026] {
            let bus = MockBus::new();
            let mut d = started(&bus, pid);
            d.show_frame(&picture(&d)).unwrap();
            let once = bus.bulk_writes().pop().unwrap();
            bus.clear_events();
            let tick = d.capabilities().keepalive_ms.unwrap();
            for _ in 0..5000 / tick {
                bus.clock().sleep(Duration::from_millis(tick.into()));
                d.keepalive().unwrap();
            }
            assert_eq!(bus.bulk_writes(), [once]);
        }
    }

    #[test]
    fn the_vision_is_sent_upright_whatever_the_rotation() {
        let bus = MockBus::new();
        let mut d = started(&bus, 0x002E);
        assert_eq!((d.info().width, d.info().height), (480, 854));
        // Section 7: the turn each view needs before it is sent.
        for (rotation, drawn, turn) in [
            ("0", (480, 854), 180),
            ("180", (480, 854), 0),
            ("90", (854, 480), 270),
            ("270", (854, 480), 90),
        ] {
            d.set_option("rotation", &json!(rotation)).unwrap();
            assert_eq!((d.info().width, d.info().height), drawn);
            // A white corner, to see where it goes.
            let mut rgba = Frame::solid(drawn.0, drawn.1, [0, 0, 0]).into_rgba();
            rgba[..3].fill(255);
            let frame = Frame::from_rgba(drawn.0, drawn.1, rgba).unwrap();
            assert_eq!(d.painter().turned(&frame), frame.rotated(turn));
            d.show_frame(&frame).unwrap();
            let (_, sent) = bus.bulk_writes().pop().unwrap();
            let info = jpeg_info(&unpacked(&sent).unwrap()).unwrap();
            assert_eq!((info.width, info.height), (480, 854));
            assert!(info.baseline);
        }
    }

    #[test]
    fn a_jpeg_that_fills_its_packets_gets_a_zero_behind_it() {
        let wire = wire(0x0027).unwrap();
        let mut jpeg = wire
            .painter()
            .payload(&Frame::solid(480, 480, [9, 9, 9]))
            .unwrap();
        // A comment makes its length a multiple of 505.
        let gap = (jpeg.len() + 4).next_multiple_of(PIECE) - jpeg.len();
        let mut comment = vec![0xFF, 0xFE];
        comment.extend(((gap - 2) as u16).to_be_bytes());
        comment.resize(gap, 7);
        jpeg.splice(2..2, comment);
        assert_eq!(jpeg.len() % PIECE, 0);
        let m = wire.message(&jpeg);
        assert_eq!(m.len(), (jpeg.len() / PIECE + 3) * PACKET);
        assert_eq!(unpacked(&m).unwrap(), [&jpeg[..], &[0]].concat());
        assert_eq!(wire.check(0x02, &m), Ok(()));
    }

    #[test]
    fn a_failed_write_ends_the_connection() {
        for fail in [Fail::Timeout, Fail::Stall, Fail::Short(10)] {
            let bus = MockBus::new();
            let mut d = started(&bus, 0x0027);
            bus.fail_bulk_writes(1, fail);
            let r = d.set_mode(&LcdMode::Live);
            assert!(matches!(r, Err(DeviceError::Disconnected)), "{fail:?}");
            d.set_mode(&LcdMode::Live).unwrap();
            bus.fail_bulk_writes(1, fail);
            let r = d.show_frame(&picture(&d));
            assert!(matches!(r, Err(DeviceError::Disconnected)), "{fail:?}");
        }
    }

    #[test]
    fn nothing_but_the_two_messages_and_pictures_passes() {
        for pid in [0x002E, 0x0027, 0x0026] {
            let bus = MockBus::new();
            let mut d = started(&bus, pid);
            let frame = picture(&d);
            let payload = d.painter().payload(&frame).unwrap();
            let link = d.link();
            let wire = link.wire;
            let mut refuse = |endpoint: u8, m: &[u8]| {
                assert!(
                    link.write(endpoint, m, CONTROL_WAIT).is_err(),
                    "{pid:04x} {endpoint}"
                );
            };
            // Every other control message, golden packet 4 (the stored brightness)
            // among them, on every endpoint.
            for command in 0..=255u8 {
                for value in [0, 1, 2, 0x64] {
                    let mut m = padded("AA 2E", 46);
                    (m[2], m[3]) = (command, value);
                    let check = sum(&m[..44]);
                    m[44..].copy_from_slice(&check);
                    if command != 5 || value > 1 {
                        refuse(0x04, &m);
                    }
                    refuse(0x01, &m);
                    refuse(0x02, &m);
                }
                refuse(0x01, &[0xAA, command]);
                refuse(0x01, &padded(&format!("AA {command:02x}"), 13));
            }
            let mut stored = padded("AA 2E 04 01 64", 46);
            stored[44..].copy_from_slice(&[0x41, 0x01]);
            refuse(0x04, &stored);
            // A picture with any header byte changed, cut short, or too long.
            let good = wire.message(&payload);
            let ep = wire.ep_pictures();
            assert_eq!(wire.check(ep, &good), Ok(()));
            for at in 0..13 {
                let mut m = good.clone();
                m[at] ^= 0x10;
                refuse(ep, &m);
            }
            refuse(ep, &good[..good.len() - 1]);
            refuse(ep, &[&good[..], &[0; 512]].concat());
            refuse(ep, &[]);
            refuse(0x04, &good);
            refuse(ep, &wire.message(&payload[..payload.len() - 2]));
            assert!(bus.bulk_writes().is_empty(), "nothing went out");
        }
    }

    #[test]
    fn only_the_three_screens_are_listed() {
        for pid in [
            0x0009, 0x002D, 0x0030, 0x0031, 0x0032, 0x0036, 0x0037, 0x0001,
        ] {
            assert!(wire(pid).is_none(), "{pid:04x}");
        }
        assert!(SUPPORTED.iter().all(|e| wire(e.pid).is_some()));
    }
}
