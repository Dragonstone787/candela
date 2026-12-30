//! The 3.9-inch screen (480×128) of Thermaltake's Tower 500 case (`264A:233D`). Live
//! pictures only; nothing is stored on it. The screens of the RC Pro, Toughliquid Ultra
//! and Floe RC Ultra coolers speak another protocol: [`cooler`].
//!
//! **Experimental**, untested on real hardware. Built from section 7.6 of
//! `docs/protocols/thermaltake.md` alone.
//!
//! - **Two HID interfaces, no report ids:** 0 takes messages of 440 bytes and answers
//!   them, 1 takes the pictures in packets of 1024 bytes and answers in 16.
//! - **Start:** six messages, each answered before the next, then the brightness,
//!   always 100 %: Candela dims the picture instead.
//! - **Sign of life:** a question about once a second. Three without an answer, or
//!   three pictures without theirs, end the connection, which is then opened afresh.
//! - **A picture** is a JPEG in up to 255 packets. The first one holds their number,
//!   the others count from 1.
//!
//! [`Control::ALL`] and one picture at a time are all that goes out. The messages that
//! restart the screen (`FF`) and that switch pictures on in its sister with the round
//! screen (`1B`) aren't among them. That sister (`233C`) isn't opened: whether it stores
//! what it is sent isn't known.

mod cooler;

use super::SupportedLcd;
use super::picture_screen::{PictureLink, PictureScreen, Traits};
use super::thermalright_screens::{Painter, Panel, Pixels};
use crate::clock::{Clock, SystemClock};
use crate::device::{LcdDevice, LcdInfo, LcdShape};
use crate::transport::HidIo;
use crate::transport::hid::{find_again, open_with_reports, physical_key, stable_id};
use candela_core::{DeviceError, DeviceResult};
use std::sync::Arc;
use std::time::Duration;

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "thermaltake_lcd";

const HOLDERS: &str = "Thermaltake's TT RGB PLUS may hold the screen; quit it and retry";

/// The interface the pictures go to; the control interface is the entry's own.
const PICTURES: i32 = 1;
const CONTROL_LEN: usize = 440;
const PACKET: usize = 1024;
const PICTURE_ANSWER_LEN: usize = 16;
/// JPEG bytes in one packet, behind its four of header.
const PIECE: usize = 1020;
/// The number of packets has to fit in one byte.
const JPEG_MAX: usize = 255 * PIECE;
const PICTURE_KIND: u8 = 0x08;
const PICTURE_TAKEN: [u8; 3] = [0x08, 0x81, 0x00];

/// For an answer to a message.
const ANSWER_WAIT: Duration = Duration::from_millis(300);
/// For the answer after a whole picture.
const TAKEN_WAIT: Duration = Duration::from_secs(1);
/// Unanswered signs of life, or pictures, in a row that end the connection.
const SILENT_MAX: u8 = 3;
/// Waiting answers dropped at a time.
const DRAIN_MAX: usize = 32;

const PANEL: Panel = Panel::new("", (480, 128), Pixels::Jpeg { limit: JPEG_MAX }, 0);

const fn entry(name: &'static str, pid: u16, hid_interface: Option<i32>) -> SupportedLcd {
    SupportedLcd {
        driver: DRIVER,
        vendor: "Thermaltake",
        name,
        vid: 0x264A,
        pid,
        hid_interface,
        usb_bulk: false,
        experimental: true,
    }
}

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedLcd] = &[
    entry("Tower 500 screen", 0x233D, Some(0)),
    entry("RC Pro screen", 0x232A, None),
    entry("Toughliquid Ultra / Floe RC Ultra screen", 0x2328, None),
];

const TRAITS: Traits = Traits {
    // No faster rate is known.
    max_fps: 2.0,
    default_fps: 2.0,
    // The sign of life keeps the picture; T sends one at least every 60 s.
    repeat: Duration::from_secs(30),
    tick: Duration::from_secs(1),
    // What it shows afterwards isn't stated.
    has_device_mode: false,
    can_turn_off: false,
    stops_readings: false,
    notes: &["Quit Thermaltake's TT RGB PLUS first: it uses the same screen."],
};

/// The messages on the control interface: a closed list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Serial,
    Firmware,
    /// Two reads of the start whose meaning isn't described.
    Start84,
    Start81,
    FullBrightness,
    SignOfLife,
}

impl Control {
    #[cfg(test)]
    const ALL: [Control; 6] = [
        Control::Serial,
        Control::Firmware,
        Control::Start84,
        Control::Start81,
        Control::FullBrightness,
        Control::SignOfLife,
    ];

    const START: [Control; 6] = [
        Control::Serial,
        Control::Firmware,
        Control::Serial,
        Control::Firmware,
        Control::Start84,
        Control::Start81,
    ];

    fn bytes(self) -> [u8; CONTROL_LEN] {
        let (command, argument) = match self {
            Control::Serial => (0x85, 0),
            Control::Firmware => (0x87, 0),
            Control::Start84 => (0x84, 0),
            Control::Start81 => (0x81, 0),
            Control::FullBrightness => (0x12, 100),
            Control::SignOfLife => (0x82, 0),
        };
        let mut m = [0; CONTROL_LEN];
        m[..5].copy_from_slice(&[command, 0x01, 0x00, 0x80, argument]);
        m
    }
}

/// A JPEG as the packets that carry it.
fn packets(jpeg: &[u8]) -> Vec<[u8; PACKET]> {
    let pieces = jpeg.chunks(PIECE);
    let total = pieces.len() as u16;
    pieces
        .enumerate()
        .map(|(i, piece)| {
            let (number, flag) = match i {
                0 => (total, 0x80),
                i => (i as u16, 0x00),
            };
            let n = number.to_le_bytes();
            let mut p = [0; PACKET];
            p[..4].copy_from_slice(&[PICTURE_KIND, n[0], n[1], flag]);
            p[4..4 + piece.len()].copy_from_slice(piece);
            p
        })
        .collect()
}

struct Parts {
    control: Box<dyn HidIo>,
    pictures: Box<dyn HidIo>,
}

type Opener = Box<dyn FnMut() -> DeviceResult<Parts> + Send>;

/// Drops the answers still waiting, so that none counts for the next message.
fn drain(hid: &mut dyn HidIo) -> DeviceResult<()> {
    let mut old = [0; CONTROL_LEN];
    for _ in 0..DRAIN_MAX {
        match hid.read(&mut old, Duration::ZERO) {
            Ok(_) => {}
            Err(DeviceError::Timeout) => break,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Writes one report behind the HID layer's zero byte.
fn write(hid: &mut dyn HidIo, report: &[u8]) -> DeviceResult<()> {
    let r = hid.write(&[&[0], report].concat());
    r.map_err(|e| {
        tracing::warn!("a write to the Tower 500's screen failed ({e})");
        DeviceError::Disconnected
    })
}

/// The way to one screen.
struct Link {
    opener: Opener,
    clock: Arc<dyn Clock>,
    parts: Option<Parts>,
    /// Signs of life in a row without an answer.
    silent: u8,
    /// Pictures in a row without one.
    untaken: u8,
}

impl Link {
    fn parts(&mut self) -> DeviceResult<&mut Parts> {
        self.parts.as_mut().ok_or(DeviceError::Disconnected)
    }

    fn tell(&mut self, message: Control) -> DeviceResult<()> {
        let control = self.parts()?.control.as_mut();
        drain(control)?;
        write(control, &message.bytes())
    }

    /// Reads reports from one interface until one starts with `wanted`. Returns
    /// whether one did, and whether anything came at all.
    fn wait_for(
        &mut self,
        pictures: bool,
        wanted: &[u8],
        wait: Duration,
    ) -> DeviceResult<(bool, bool)> {
        let clock = Arc::clone(&self.clock);
        let parts = self.parts()?;
        let hid = match pictures {
            true => parts.pictures.as_mut(),
            false => parts.control.as_mut(),
        };
        let end = clock.now() + wait;
        let mut any = false;
        // Counted too: a screen that talks without end must not hold Candela up.
        for _ in 0..DRAIN_MAX {
            let left = end.saturating_duration_since(clock.now());
            if left.is_zero() {
                break;
            }
            let mut buf = [0; CONTROL_LEN];
            match hid.read(&mut buf, left) {
                Ok(n) if buf[..n].starts_with(wanted) => return Ok((true, true)),
                Ok(_) => any = true,
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            }
        }
        Ok((false, any))
    }

    fn greet(&mut self) -> DeviceResult<()> {
        for message in Control::START {
            self.tell(message)?;
            // What these answers look like isn't described: one that repeats the
            // command ends the wait, another is taken once it is over.
            let (_, any) = self.wait_for(false, &message.bytes()[..1], ANSWER_WAIT)?;
            if !any {
                return Err(DeviceError::Io(format!(
                    "the screen didn't answer {:02x}",
                    message.bytes()[0]
                )));
            }
        }
        self.tell(Control::FullBrightness)
    }
}

impl PictureLink for Link {
    fn open(&mut self) -> DeviceResult<()> {
        self.close();
        (self.silent, self.untaken) = (0, 0);
        self.parts = Some((self.opener)()?);
        self.greet().inspect_err(|_| self.parts = None)
    }

    fn show(&mut self, payload: &[u8]) -> DeviceResult<()> {
        PANEL
            .check_payload(payload)
            .map_err(DeviceError::Protocol)?;
        let pictures = self.parts()?.pictures.as_mut();
        drain(pictures)?;
        for packet in packets(payload) {
            write(pictures, &packet)?;
        }
        if self.wait_for(true, &PICTURE_TAKEN, TAKEN_WAIT)?.0 {
            self.untaken = 0;
            return Ok(());
        }
        self.untaken += 1;
        Err(match self.untaken {
            SILENT_MAX.. => DeviceError::Disconnected,
            _ => DeviceError::Timeout,
        })
    }

    fn sign_of_life(&mut self) -> DeviceResult<()> {
        self.tell(Control::SignOfLife)?;
        let wanted = &Control::SignOfLife.bytes()[..4];
        if self.wait_for(false, wanted, ANSWER_WAIT)?.0 {
            self.silent = 0;
            return Ok(());
        }
        self.silent += 1;
        match self.silent {
            SILENT_MAX.. => Err(DeviceError::Disconnected),
            _ => Ok(()),
        }
    }

    fn close(&mut self) {
        self.parts = None;
    }
}

/// What is known of a matched screen before it is opened.
fn listed(info: &hidapi::DeviceInfo, entry: &SupportedLcd, shape: LcdShape) -> LcdInfo {
    LcdInfo {
        id: stable_id(DRIVER, info),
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
        shape,
    }
}

/// Lists a matched screen; it is opened when it is started, its interfaces only with
/// the described report sizes.
pub fn open(
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    if let Some(model) = cooler::Model::of(entry.pid) {
        return Ok(cooler::open(info, entry, model));
    }
    let lcd = listed(info, entry, LcdShape::Rectangle);
    let wanted = lcd.id.clone();
    let opener = move || {
        let (api, control) =
            find_again(|d| entry.matches_hid(d) && stable_id(DRIVER, d) == wanted)?;
        let unit = physical_key(&control);
        let pictures = api
            .device_list()
            .find(|d| d.interface_number() == PICTURES && physical_key(d) == unit)
            .ok_or(DeviceError::Disconnected)?;
        let sized = |info, out: usize, inp: usize| {
            open_with_reports(&api, info, HOLDERS, out as u32, Some(inp as u32))
        };
        Ok(Parts {
            control: Box::new(sized(&control, CONTROL_LEN, CONTROL_LEN)?),
            pictures: Box::new(sized(pictures, PACKET, PICTURE_ANSWER_LEN)?),
        })
    };
    let clock = Arc::new(SystemClock);
    let link = Link {
        opener: Box::new(opener),
        clock: clock.clone(),
        parts: None,
        silent: 0,
        untaken: 0,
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
    use crate::frame::Frame;
    use crate::transport::mock::{Event, Fail, MockBus, Reply};

    /// The control interface and the pictures' one.
    struct Buses {
        control: MockBus,
        pictures: MockBus,
    }

    impl Buses {
        /// A screen that answers everything, behind a report nobody asked for.
        fn answering() -> Self {
            let b = Self {
                control: MockBus::new(),
                pictures: MockBus::new(),
            };
            b.control.respond(|e| match e {
                Event::HidWrite(r) => vec![
                    Reply::Hid(vec![0x55; 440]),
                    Reply::Hid(padded(&format!("{:02x} 01 00 80", r[1]), 440)),
                ],
                _ => vec![],
            });
            let mut left = 0;
            b.pictures.respond(move |e| {
                let Event::HidWrite(r) = e else {
                    return vec![];
                };
                if r[4] == 0x80 {
                    left = r[2];
                }
                left -= 1;
                match left {
                    0 => vec![Reply::Hid(padded("08 81 00", 16))],
                    _ => vec![],
                }
            });
            b
        }

        fn screen(&self) -> PictureScreen<Link> {
            let (control, pictures) = (self.control.clone(), self.pictures.clone());
            let opener = move || {
                Ok(Parts {
                    control: Box::new(control.hid()),
                    pictures: Box::new(pictures.hid()),
                })
            };
            let clock = self.control.clock();
            let link = Link {
                opener: Box::new(opener),
                clock: clock.clone(),
                parts: None,
                silent: 0,
                untaken: 0,
            };
            let info = test_info(DRIVER);
            PictureScreen::new(info, link, Painter::new(PANEL), TRAITS, clock)
        }

        fn clear(&self) {
            self.control.clear_events();
            self.pictures.clear_events();
        }
    }

    /// A control message as it goes out: behind the HID layer's zero, padded.
    fn sent(text: &str) -> Vec<u8> {
        padded(&format!("00 {text}"), 441)
    }

    fn frame() -> Frame {
        Frame::solid(480, 128, [200, 40, 90])
    }

    #[test]
    fn the_start_matches_the_description() {
        let b = Buses::answering();
        let mut d = b.screen();
        d.start().unwrap();
        let first = ["85", "87", "85", "87", "84", "81"];
        let mut expected: Vec<_> = first
            .iter()
            .map(|c| sent(&format!("{c} 01 00 80")))
            .collect();
        expected.push(sent("12 01 00 80 64"));
        assert_eq!(b.control.hid_writes(), expected);
        assert!(b.pictures.events().is_empty());
        assert!(b.control.elapsed() < Duration::from_millis(100));
    }

    #[test]
    fn a_picture_matches_the_golden_packets() {
        let p = packets(&[0x11; 1500]);
        let mut first = padded("08 02 00 80", 4);
        first.resize(1024, 0x11);
        let mut second = padded("08 01 00 00", 4);
        second.resize(484, 0x11);
        second.resize(1024, 0);
        assert_eq!(p.concat(), [first, second].concat());
        // A whole one: put together again, it is the JPEG.
        let b = Buses::answering();
        let mut d = b.screen();
        d.start().unwrap();
        b.clear();
        d.show_frame(&frame()).unwrap();
        d.show_frame(&frame()).unwrap();
        assert!(b.control.hid_writes().is_empty());
        let w = b.pictures.hid_writes();
        let half = &w[..w.len() / 2];
        assert_eq!(w[w.len() / 2..], *half);
        assert_eq!(usize::from(half[0][2]), half.len());
        assert!(half.iter().all(|r| r.len() == 1025 && r[..2] == [0, 8]));
        let mut jpeg: Vec<u8> = half.iter().flat_map(|r| r[5..].to_vec()).collect();
        while jpeg.last() == Some(&0) {
            jpeg.pop();
        }
        let info = jpeg_info(&jpeg).unwrap();
        assert_eq!((info.width, info.height), (480, 128));
        assert!(info.baseline);
        // Two a second at most.
        assert!(b.control.elapsed() >= Duration::from_millis(500));
    }

    #[test]
    fn a_silent_screen_isnt_started() {
        let b = Buses {
            control: MockBus::new(),
            pictures: MockBus::new(),
        };
        let mut d = b.screen();
        assert!(d.start().is_err());
        assert_eq!(b.control.hid_writes(), [sent("85 01 00 80")]);
        assert!(d.show_frame(&frame()).is_err());
        // An answer of another shape is taken, as none is described.
        b.control.respond(|e| match e {
            Event::HidWrite(_) => vec![Reply::Hid(vec![0x01; 440])],
            _ => vec![],
        });
        d.start().unwrap();
    }

    #[test]
    fn it_is_asked_for_a_sign_of_life_and_given_up_after_three() {
        let b = Buses::answering();
        let mut d = b.screen();
        d.start().unwrap();
        d.keepalive().unwrap();
        d.show_frame(&frame()).unwrap();
        b.clear();
        let life = sent("82 01 00 80");
        for _ in 0..29 {
            b.control.clock().sleep(Duration::from_secs(1));
            d.keepalive().unwrap();
        }
        assert_eq!(b.control.hid_writes(), vec![life; 29]);
        assert!(b.pictures.hid_writes().is_empty());
        b.control.clock().sleep(Duration::from_secs(1));
        d.keepalive().unwrap();
        assert!(!b.pictures.hid_writes().is_empty(), "the still picture");
        // Other reports don't count as the answer.
        b.control.respond(|e| match e {
            Event::HidWrite(_) => vec![Reply::Hid(vec![0x55; 440])],
            _ => vec![],
        });
        d.keepalive().unwrap();
        d.keepalive().unwrap();
        let third = d.keepalive();
        assert!(matches!(third, Err(DeviceError::Disconnected)));
    }

    #[test]
    fn pictures_without_an_answer_end_the_connection() {
        let b = Buses::answering();
        let mut d = b.screen();
        d.start().unwrap();
        b.pictures.respond(|_| vec![]);
        // A late answer doesn't count for the next picture.
        b.pictures.push_hid(padded("08 81 00", 16));
        assert!(matches!(d.show_frame(&frame()), Err(DeviceError::Timeout)));
        assert!(matches!(d.show_frame(&frame()), Err(DeviceError::Timeout)));
        let third = d.show_frame(&frame());
        assert!(matches!(third, Err(DeviceError::Disconnected)));
        // So does a failed write, at once.
        d.start().unwrap();
        d.set_mode(&LcdMode::Live).unwrap();
        b.clear();
        b.pictures.fail_hid_writes(1, Fail::Timeout);
        let failed = d.show_frame(&frame());
        assert!(matches!(failed, Err(DeviceError::Disconnected)));
        assert_eq!(b.pictures.hid_writes().len(), 1);
    }

    #[test]
    fn nothing_but_the_listed_messages_and_pictures_goes_out() {
        // Never the restart (FF), the live switch (1B) or the brightness but 100 %.
        let listed: Vec<Vec<u8>> = [
            "85 01 00 80",
            "87 01 00 80",
            "84 01 00 80",
            "81 01 00 80",
            "12 01 00 80 64",
            "82 01 00 80",
        ]
        .iter()
        .map(|t| padded(t, 440))
        .collect();
        assert_eq!(Control::ALL.map(|c| c.bytes().to_vec()).to_vec(), listed);
        let b = Buses::answering();
        let mut d = b.screen();
        d.start().unwrap();
        b.clear();
        let good = d.painter().payload(&frame()).unwrap();
        for bad in [
            vec![],
            vec![0xFF; 1020],
            [&good[..], &vec![0; JPEG_MAX]].concat(),
        ] {
            assert!(d.link().show(&bad).is_err());
        }
        let other = Painter::new(Panel {
            width: 480,
            height: 480,
            ..PANEL
        })
        .payload(&Frame::solid(480, 480, [0; 3]))
        .unwrap();
        assert!(d.link().show(&other).is_err());
        for mode in [LcdMode::Off, LcdMode::Device] {
            assert!(d.set_mode(&mode).is_err());
        }
        assert!(b.pictures.hid_writes().is_empty(), "nothing went out");
        // A whole session.
        d.set_brightness(30).unwrap();
        d.show_frame(&frame()).unwrap();
        d.keepalive().unwrap();
        d.stop().unwrap();
        for r in b.control.hid_writes() {
            assert!(r[0] == 0 && listed.contains(&r[1..].to_vec()));
        }
        assert!(b.pictures.hid_writes().iter().all(|r| r[..2] == [0, 8]));
    }

    #[test]
    fn only_the_known_screens_are_listed() {
        let ids: Vec<u16> = SUPPORTED.iter().map(|e| e.pid).collect();
        assert_eq!(ids, [0x233D, 0x232A, 0x2328]);
        let coolers = ids.iter().filter(|pid| cooler::Model::of(**pid).is_some());
        assert_eq!(coolers.count(), 2);
        assert!(cooler::Model::of(0x233D).is_none());
    }
}
