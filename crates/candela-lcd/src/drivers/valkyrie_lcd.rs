//! The 480×480 screen of Valkyrie's VK B360-LCD cooler (`374A:A005`) on raw USB. Live
//! pictures only; nothing is stored on the cooler.
//!
//! **Experimental**, untested on real hardware. Built from
//! `docs/protocols/valkyrie-lcd.md` alone, which rests on one source that three more
//! agree with.
//!
//! - **Three commands:** a greeting, the screen information, and the announcement of a
//!   picture. Each is answered with its own number and bit 15 set.
//! - **Before the first picture** the screen information is read: a screen that names
//!   another size or pixel format isn't opened, and what it named goes to the log.
//! - **A picture** is 460,800 bytes of 16-bit pixels in writes of 131,072 bytes, each
//!   full one followed by an empty write.
//! - **After an error** the endpoints are cleared and read empty, and the picture goes
//!   out once more; after three lost pictures in a row the screen is opened afresh.
//! - **Red and blue** may be the other way round on some units: an option swaps them.
//!
//! The screen is opened only with its product text, and its interface and both bulk
//! endpoints are taken from its descriptor, never fixed numbers. Valkyrie's other
//! screens (`345F:9132`, a display chip other makers use too) aren't opened, and the
//! closing command, which blanks the screen, is never sent. On Windows the screen
//! opens only if it has the WinUSB driver already.

use super::SupportedLcd;
use super::picture_screen::{PictureLink, PictureScreen, Traits, wait_before_opening};
use super::thermalright_screens::{Painter, Panel, Pixels};
use crate::clock::{Clock, SystemClock};
use crate::device::{LcdDevice, LcdInfo, LcdShape};
use crate::transport::usb::{self, InterfaceShape, NusbBulk};
use crate::transport::{BulkIo, stable_tail};
use candela_core::{DeviceError, DeviceResult};
use std::sync::Arc;
use std::time::Duration;

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "valkyrie_lcd";

const HOLDERS: &str = "Valkyrie's Myth.Cool may hold the screen; quit it and retry";
const PRODUCT: &str = "Vk-Copl-08";

const WAIT: Duration = Duration::from_secs(2);
const DRAIN_WAIT: Duration = Duration::from_millis(20);
const DRAIN_MAX: usize = 4;
const ANSWER_MAX: usize = 512;
/// One write of pixels; an empty one follows a full one.
const BLOCK: usize = 131_072;
/// Pictures lost in a row before the screen is opened afresh.
const LOST_MAX: u8 = 3;
const OPEN_GAP: Duration = Duration::from_secs(5);
/// What the screen information has to say (section 13 of the description): format,
/// bits a pixel, bytes a row, width, height, a number nobody explains (`None`: any),
/// bytes a picture.
const INFO: [Option<u32>; 7] = [
    Some(0x0E),
    Some(16),
    Some(960),
    Some(480),
    Some(480),
    None,
    Some(460_800),
];

/// The three commands there are here, as they go out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Greet,
    Info,
    Announce,
}

impl Command {
    const fn bytes(self) -> &'static [u8] {
        match self {
            Command::Greet => &[0x03, 0x10, 4, 0, 0, 0, 0x45, 0x23, 0x01, 0x00],
            // No data.
            Command::Info => &[0x01, 0x00, 0, 0, 0, 0],
            // 460,800 bytes.
            Command::Announce => &[0x01, 0x10, 4, 0, 0, 0, 0x00, 0x08, 0x07, 0x00],
        }
    }

    fn answered_by(self, answer: &[u8]) -> bool {
        let sent = self.bytes();
        answer.starts_with(&[sent[0], sent[1] | 0x80])
    }
}

/// The screen's bulk endpoints, as its descriptor gives them (OUT 0x02 and IN 0x81 on
/// the units the description knows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ends {
    out: u8,
    inp: u8,
}

impl Ends {
    /// The one bulk OUT and the one bulk IN endpoint of an interface; nothing when it
    /// has more or fewer of either, as which one to take would be a guess.
    fn of(shape: &InterfaceShape) -> Option<Self> {
        match (shape.outs().as_slice(), shape.ins().as_slice()) {
            (&[out], &[inp]) => Some(Self { out, inp }),
            _ => None,
        }
    }
}

/// Checks the answer to [`Command::Info`]: 28 bytes of seven numbers, low byte first,
/// as [`INFO`] wants them. The error names what the screen said.
fn check_info(answer: &[u8]) -> Result<(), String> {
    let head = [0x01, 0x80, 28, 0, 0, 0];
    let data = answer.strip_prefix(&head[..]).and_then(|d| d.get(..28));
    let Some(data) = data else {
        let start = &answer[..answer.len().min(10)];
        return Err(format!("{} bytes starting {start:02x?}", answer.len()));
    };
    let n: Vec<u32> = data
        .chunks(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    if n.iter().zip(INFO).all(|(got, wanted)| wanted.is_none_or(|w| w == *got)) {
        return Ok(());
    }
    Err(format!(
        "format {:#04x}, {} bits a pixel, {} bytes a row, {}×{}, {} bytes a picture, \
         unexplained number {}",
        n[0], n[1], n[2], n[3], n[4], n[6], n[5]
    ))
}

fn panel() -> Panel {
    Panel {
        may_swap: true,
        ..Panel::new("", (480, 480), Pixels::Bgr565Le, 0)
    }
}

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedLcd] = &[SupportedLcd {
    driver: DRIVER,
    vendor: "Valkyrie",
    name: "VK B360-LCD",
    vid: 0x374A,
    pid: 0xA005,
    hid_interface: None,
    usb_bulk: true,
    experimental: true,
}];

const TRAITS: Traits = Traits {
    max_fps: 30.0,
    default_fps: 10.0,
    // About every 180 ms.
    repeat: Duration::from_millis(150),
    tick: Duration::from_millis(60),
    // What it shows without pictures is open (question 1 of the description).
    has_device_mode: false,
    can_turn_off: false,
    stops_readings: false,
    notes: &[
        "Quit Valkyrie's Myth.Cool first: it holds the screen.",
        "If red and blue are the wrong way round, turn on the option that swaps them.",
    ],
};

/// Opens the screen's interface, looked for afresh each time, with its endpoints.
type Opener = Box<dyn FnMut() -> DeviceResult<(Box<dyn BulkIo>, Ends)> + Send>;

/// The way to one screen.
struct Link {
    /// The screen's id, for [`wait_before_opening`].
    id: String,
    opener: Opener,
    clock: Arc<dyn Clock>,
    bulk: Option<(Box<dyn BulkIo>, Ends)>,
    lost: u8,
}

impl Link {
    fn bulk(&mut self) -> DeviceResult<(&mut dyn BulkIo, Ends)> {
        match &mut self.bulk {
            Some((b, ends)) => Ok((b.as_mut(), *ends)),
            None => Err(DeviceError::Disconnected),
        }
    }

    /// Sends a command and takes its own answer only.
    fn ask(&mut self, command: Command) -> DeviceResult<Vec<u8>> {
        let mut answer = [0; ANSWER_MAX];
        let (bulk, ends) = self.bulk()?;
        let n = bulk.exchange(ends.out, command.bytes(), ends.inp, &mut answer, WAIT)?;
        if command.answered_by(&answer[..n]) {
            return Ok(answer[..n].to_vec());
        }
        Err(DeviceError::Protocol(format!(
            "the screen answered {command:?} with {:02x?}",
            &answer[..n.min(8)]
        )))
    }

    /// Reads the screen information and takes only the described screen. What another
    /// one names goes to the log.
    fn check_screen(&mut self) -> DeviceResult<()> {
        let why = match self.ask(Command::Info) {
            Ok(answer) => match check_info(&answer) {
                Ok(()) => return Ok(()),
                Err(why) => why,
            },
            Err(DeviceError::Protocol(why)) => why,
            Err(e) => return Err(e),
        };
        tracing::warn!("the VK B360-LCD isn't opened: its screen information says {why}");
        Err(DeviceError::Unsupported(format!(
            "not the described screen: its screen information says {why}"
        )))
    }

    /// Sends one whole picture's pixels.
    fn pixels(&mut self, payload: &[u8]) -> DeviceResult<()> {
        panel()
            .check_payload(payload)
            .map_err(DeviceError::Protocol)?;
        let (bulk, ends) = self.bulk()?;
        let mut write = |data: &[u8]| match bulk.write(ends.out, data, WAIT)? {
            n if n == data.len() => Ok(()),
            n => Err(DeviceError::Io(format!("{n} of {} bytes sent", data.len()))),
        };
        for block in payload.chunks(BLOCK) {
            write(block)?;
            if block.len() == BLOCK {
                write(&[])?;
            }
        }
        Ok(())
    }

    fn try_picture(&mut self, payload: &[u8]) -> DeviceResult<()> {
        self.ask(Command::Announce)?;
        self.pixels(payload)
    }

    /// Clears both endpoints and reads the answers still waiting.
    fn tidy(&mut self) -> DeviceResult<()> {
        let (bulk, ends) = self.bulk()?;
        for endpoint in [ends.out, ends.inp] {
            if let Err(e) = bulk.clear_halt(endpoint) {
                tracing::debug!("clearing {endpoint:#04x} of the VK B360-LCD: {e}");
            }
        }
        let mut old = [0; ANSWER_MAX];
        for _ in 0..DRAIN_MAX {
            match bulk.read(ends.inp, &mut old, DRAIN_WAIT) {
                Ok(_) => {}
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                Err(_) => break,
            }
        }
        Ok(())
    }

    /// Runs `step`, and once more after tidying up.
    fn twice(&mut self, step: impl Fn(&mut Self) -> DeviceResult<()>) -> DeviceResult<()> {
        match step(self) {
            Ok(()) => return Ok(()),
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(e) => tracing::debug!("VK B360-LCD: {e}; trying once more"),
        }
        self.tidy()?;
        step(self)
    }
}

impl PictureLink for Link {
    fn open(&mut self) -> DeviceResult<()> {
        self.close();
        self.lost = 0;
        wait_before_opening(&self.id, OPEN_GAP, self.clock.as_ref());
        let (mut bulk, ends) = (self.opener)()?;
        for endpoint in [ends.out, ends.inp] {
            if let Err(e) = bulk.clear_halt(endpoint) {
                tracing::debug!("clearing {endpoint:#04x} of the VK B360-LCD: {e}");
            }
        }
        self.bulk = Some((bulk, ends));
        let greeted = self.twice(|l| l.ask(Command::Greet).map(drop));
        greeted.and_then(|()| self.check_screen()).inspect_err(|_| {
            self.bulk = None;
        })
    }

    fn show(&mut self, payload: &[u8]) -> DeviceResult<()> {
        let result = self.twice(|l| l.try_picture(payload));
        match &result {
            Ok(()) => self.lost = 0,
            Err(e) => {
                self.lost += 1;
                if self.lost >= LOST_MAX {
                    tracing::warn!("the VK B360-LCD took no picture three times ({e})");
                    return Err(DeviceError::Disconnected);
                }
            }
        }
        result
    }

    fn close(&mut self) {
        self.bulk = None;
    }
}

/// Opens the screen's interface: the one with a bulk OUT and a bulk IN endpoint, both
/// taken from its descriptor.
fn open_bulk(dev: nusb::DeviceInfo) -> DeviceResult<(Box<dyn BulkIo>, Ends)> {
    if !is_the_screen(dev.product_string()) {
        return Err(not_the_screen());
    }
    let interface = usb::find_interface(&dev, HOLDERS, |s| Ends::of(s).is_some())?;
    let interface = interface.ok_or_else(not_the_screen)?;
    let bulk = NusbBulk::open(dev, interface, false, &[], HOLDERS)?;
    let ends = Ends::of(&bulk.shape()?).ok_or_else(not_the_screen)?;
    Ok((Box::new(bulk), ends))
}

fn is_the_screen(product: Option<&str>) -> bool {
    product.map(str::trim) == Some(PRODUCT)
}

fn not_the_screen() -> DeviceError {
    DeviceError::Unsupported("not the VK B360-LCD's product text or endpoints".into())
}

/// Lists a matched screen; it is opened when it is started.
pub fn open(
    dev: nusb::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    if !is_the_screen(dev.product_string()) {
        return Err(not_the_screen());
    }
    let serial = dev.serial_number().map(str::to_string);
    let location = usb::location(&dev);
    let place = location.clone();
    let opener = move || open_bulk(usb::find_at(entry.vid, entry.pid, &place)?);
    let id = format!(
        "{DRIVER}:{:04x}:{:04x}:{}",
        entry.vid,
        entry.pid,
        stable_tail(serial.as_deref(), &location)
    );
    let info = LcdInfo {
        id: id.clone(),
        name: entry.name.into(),
        vendor: entry.vendor.into(),
        driver: DRIVER.into(),
        location,
        serial,
        firmware: None,
        width: 0,
        height: 0,
        shape: LcdShape::Rectangle,
    };
    let clock = Arc::new(SystemClock);
    let link = Link {
        id,
        opener: Box::new(opener),
        clock: clock.clone(),
        bulk: None,
        lost: 0,
    };
    let painter = Painter::new(panel());
    Ok(Box::new(PictureScreen::new(
        info, link, painter, TRAITS, clock,
    )))
}

#[cfg(test)]
mod tests {
    use super::super::picture_screen::{padded, test_info};
    use super::*;
    use crate::device::LcdMode;
    use crate::frame::Frame;
    use crate::transport::mock::{Event, Fail, MockBus, Reply};
    use serde_json::json;

    const RED: [u8; 3] = [255, 0, 0];
    /// The screen information of golden packet 4; the sixth number isn't explained.
    const GOLDEN_INFO: [u32; 7] = [0x0E, 16, 960, 480, 480, 0, 460_800];

    fn greeting() -> Vec<u8> {
        padded("03 10 04 00 00 00 45 23 01 00", 10)
    }

    fn info_request() -> Vec<u8> {
        padded("01 00 00 00 00 00", 6)
    }

    fn announcement() -> Vec<u8> {
        padded("01 10 04 00 00 00 00 08 07 00", 10)
    }

    /// An answer to the screen information read with these seven numbers.
    fn info_answer(numbers: [u32; 7]) -> Vec<u8> {
        let mut answer = padded("01 80 1C 00 00 00", 6);
        answer.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
        answer
    }

    /// Answers as the golden packets do.
    fn answer(e: &Event) -> Vec<Reply> {
        let Event::BulkWrite { data, .. } = e else {
            return vec![];
        };
        if *data == greeting() {
            vec![Reply::Bulk(padded("03 90", 6))]
        } else if *data == info_request() {
            vec![Reply::Bulk(info_answer(GOLDEN_INFO))]
        } else if *data == announcement() {
            vec![Reply::Bulk(padded("01 90", 6))]
        } else {
            vec![]
        }
    }

    fn shape(bulk: &[(u8, usize)]) -> InterfaceShape {
        InterfaceShape {
            number: 0,
            class: 0xFF,
            bulk: bulk.to_vec(),
        }
    }

    /// A screen whose interface looks like `interface`; the endpoints are taken from
    /// it as from a real descriptor.
    fn screen_with(bus: &MockBus, interface: InterfaceShape) -> PictureScreen<Link> {
        let opened = bus.clone();
        let opener = move || {
            let ends = Ends::of(&interface).ok_or_else(not_the_screen)?;
            Ok((Box::new(opened.bulk()) as Box<dyn BulkIo>, ends))
        };
        let info = test_info(DRIVER);
        let link = Link {
            id: info.id.clone(),
            opener: Box::new(opener),
            clock: bus.clock(),
            bulk: None,
            lost: 0,
        };
        PictureScreen::new(info, link, Painter::new(panel()), TRAITS, bus.clock())
    }

    /// The screen as the description's section 2 has it.
    fn screen(bus: &MockBus) -> PictureScreen<Link> {
        screen_with(bus, shape(&[(0x02, 512), (0x81, 512)]))
    }

    fn started(bus: &MockBus) -> PictureScreen<Link> {
        bus.respond(answer);
        let mut d = screen(bus);
        d.start().unwrap();
        d
    }

    #[test]
    fn messages_match_the_golden_packets() {
        let bus = MockBus::new();
        let mut d = started(&bus);
        let cleared = [Event::ClearHalt(0x02), Event::ClearHalt(0x81)];
        assert_eq!(bus.events()[..2], cleared);
        assert_eq!(bus.bulk_writes(), [(0x02, greeting()), (0x02, info_request())]);
        for (colour, pixel) in [(RED, [0x1F, 0x00]), ([0, 0, 255], [0x00, 0xF8])] {
            bus.clear_events();
            d.show_frame(&Frame::solid(480, 480, colour)).unwrap();
            let w = bus.bulk_writes();
            assert!(w.iter().all(|w| w.0 == 0x02));
            assert_eq!(w[0].1, announcement());
            let lens: Vec<usize> = w[1..].iter().map(|w| w.1.len()).collect();
            assert_eq!(lens, [131_072, 0, 131_072, 0, 131_072, 0, 67_584]);
            let all: Vec<u8> = w.into_iter().skip(1).flat_map(|w| w.1).collect();
            assert_eq!(all, pixel.repeat(230_400));
        }
        // The swapped order.
        d.set_option("swap_red_blue", &json!(true)).unwrap();
        d.show_frame(&Frame::solid(480, 480, RED)).unwrap();
        assert_eq!(bus.bulk_writes().last().unwrap().1[..2], [0x00, 0xF8]);
    }

    #[test]
    fn both_endpoints_come_from_the_descriptor() {
        // Fixed numbers found no screen before: it has OUT 0x02, not 0x01.
        let found = |bulk: &[(u8, usize)]| Ends::of(&shape(bulk));
        let ends = |out, inp| Some(Ends { out, inp });
        assert_eq!(found(&[(0x02, 512), (0x81, 512)]), ends(0x02, 0x81));
        assert_eq!(found(&[(0x81, 512), (0x02, 512)]), ends(0x02, 0x81));
        assert_eq!(found(&[(0x01, 512), (0x82, 512)]), ends(0x01, 0x82));
        assert_eq!(found(&[(0x04, 64), (0x83, 64)]), ends(0x04, 0x83));
        // Which one to take would be a guess.
        for other in [
            &[][..],
            &[(0x02, 512)],
            &[(0x81, 512)],
            &[(0x01, 512), (0x02, 512), (0x81, 512)],
            &[(0x02, 512), (0x81, 512), (0x82, 512)],
        ] {
            assert_eq!(found(other), None, "{other:02x?}");
        }
        // Another pair is used for everything a session sends and reads.
        let bus = MockBus::new();
        bus.respond(answer);
        let mut d = screen_with(&bus, shape(&[(0x04, 64), (0x83, 64)]));
        d.start().unwrap();
        d.show_frame(&Frame::solid(480, 480, RED)).unwrap();
        assert_eq!(bus.events()[..2], [Event::ClearHalt(0x04), Event::ClearHalt(0x83)]);
        assert_eq!(bus.bulk_writes()[..2], [(0x04, greeting()), (0x04, info_request())]);
        assert_eq!(bus.bulk_writes().len(), 2 + 1 + 7);
        for event in bus.events() {
            match event {
                Event::BulkWrite { endpoint, .. } => assert_eq!(endpoint, 0x04),
                Event::BulkRead { endpoint, .. } => assert_eq!(endpoint, 0x83),
                _ => {}
            }
        }
        // An interface without a pair isn't spoken to.
        let bus = MockBus::new();
        bus.respond(answer);
        let mut d = screen_with(&bus, shape(&[(0x01, 512), (0x02, 512), (0x81, 512)]));
        assert!(matches!(d.start(), Err(DeviceError::Unsupported(_))));
        assert!(bus.events().is_empty());
    }

    #[test]
    fn a_wrong_screen_information_closes_without_a_picture() {
        let wrong_number = |at: usize, value| {
            let mut n = GOLDEN_INFO;
            n[at] = value;
            info_answer(n)
        };
        let mut shorter = info_answer(GOLDEN_INFO);
        shorter.truncate(33);
        let mut other_length = padded("01 80 18 00 00 00", 6);
        other_length.extend([0; 24]);
        let answers = [
            Some(wrong_number(0, 0x0F)),
            Some(wrong_number(1, 24)),
            Some(wrong_number(2, 640)),
            Some(wrong_number(3, 320)),
            Some(wrong_number(4, 240)),
            Some(wrong_number(6, 153_600)),
            Some(shorter),
            Some(other_length),
            // An answer to another command.
            Some(padded("03 90 04 00 00 00 00 00 00 00", 10)),
            Some(padded("01 90 04 00 00 00 00 00 00 00", 10)),
            // No answer.
            None,
        ];
        for info in answers {
            let bus = MockBus::new();
            let reply = info.clone();
            bus.respond(move |e| match e {
                Event::BulkWrite { data, .. } if *data == greeting() => {
                    vec![Reply::Bulk(padded("03 90", 6))]
                }
                Event::BulkWrite { data, .. } if *data == info_request() => {
                    reply.iter().map(|r| Reply::Bulk(r.clone())).collect()
                }
                _ => vec![],
            });
            let mut d = screen(&bus);
            let refused = d.start();
            if info.is_some() {
                assert!(matches!(refused, Err(DeviceError::Unsupported(_))), "{info:02x?}");
            } else {
                assert!(refused.is_err());
            }
            assert!(d.link().bulk.is_none(), "closed");
            assert!(d.show_frame(&Frame::solid(480, 480, RED)).is_err());
            let sent = [(0x02, greeting()), (0x02, info_request())];
            assert_eq!(bus.bulk_writes(), sent, "{info:02x?}");
        }
        // The log names the values.
        let why = check_info(&wrong_number(3, 320)).unwrap_err();
        assert_eq!(
            why,
            "format 0x0e, 16 bits a pixel, 960 bytes a row, 320×480, 460800 bytes a picture, \
             unexplained number 0"
        );
        // The number nobody explains may be anything.
        assert_eq!(check_info(&wrong_number(5, 0xDEAD_BEEF)), Ok(()));
        // Bytes after the 28 change nothing.
        let mut longer = info_answer(GOLDEN_INFO);
        longer.extend([0xFF; 4]);
        assert_eq!(check_info(&longer), Ok(()));
    }

    #[test]
    fn a_silent_screen_is_greeted_twice_and_given_up() {
        let bus = MockBus::new();
        let mut d = screen(&bus);
        assert!(d.start().is_err());
        assert_eq!(bus.bulk_writes(), vec![(0x02, greeting()); 2]);
        assert!(bus.elapsed() < Duration::from_secs(5));
        assert!(d.show_frame(&Frame::solid(480, 480, RED)).is_err());
        // Not opened again within 5 s of the first time.
        let _ = d.start();
        assert!(bus.elapsed() >= Duration::from_secs(9));
        // A late answer to something else is read away, then it is greeted again.
        bus.respond(answer);
        bus.push_bulk(padded("01 90", 6));
        d.start().unwrap();
    }

    #[test]
    fn a_lost_picture_is_tried_once_more_and_three_open_it_afresh() {
        let bus = MockBus::new();
        let mut d = started(&bus);
        let frame = Frame::solid(480, 480, RED);
        d.set_mode(&LcdMode::Live).unwrap();
        bus.clear_events();
        for fail in [Fail::Stall, Fail::Timeout, Fail::Short(512)] {
            bus.clear_events();
            bus.fail_bulk_writes(1, fail);
            let shown = d.show_frame(&frame);
            shown.unwrap();
            assert!(bus.events().contains(&Event::ClearHalt(0x81)));
        }
        // Announcements without an answer.
        bus.respond(|_| vec![]);
        assert!(matches!(d.show_frame(&frame), Err(DeviceError::Timeout)));
        assert!(matches!(d.show_frame(&frame), Err(DeviceError::Timeout)));
        let third = d.show_frame(&frame);
        assert!(matches!(third, Err(DeviceError::Disconnected)));
        // The wrong answer is an error too.
        bus.respond(|e| match e {
            Event::BulkWrite { .. } => vec![Reply::Bulk(padded("03 90", 6))],
            _ => vec![],
        });
        assert!(d.show_frame(&frame).is_err());
        bus.fail_bulk_writes(1, Fail::Disconnected);
        let gone = d.show_frame(&frame);
        assert!(matches!(gone, Err(DeviceError::Disconnected)));
    }

    #[test]
    fn a_still_picture_goes_out_about_every_180_ms() {
        let bus = MockBus::new();
        let mut d = started(&bus);
        d.show_frame(&Frame::solid(480, 480, RED)).unwrap();
        bus.clear_events();
        for _ in 0..30 {
            bus.clock().sleep(Duration::from_millis(60));
            d.keepalive().unwrap();
        }
        let sent = bus.bulk_writes();
        let pictures = sent.iter().filter(|w| w.1 == announcement()).count();
        assert_eq!(pictures, 10);
    }

    #[test]
    fn nothing_but_the_three_commands_and_pictures_goes_out() {
        // Commands are a closed list, and pixels go out only as one whole picture; the
        // closing command isn't among them.
        let known = [greeting(), info_request(), announcement()];
        for c in [Command::Greet, Command::Info, Command::Announce] {
            assert!(known.contains(&c.bytes().to_vec()));
        }
        let bus = MockBus::new();
        let mut d = started(&bus);
        bus.clear_events();
        for bad in [
            padded("32 00 04 00 00 00 D2 04 00 00", 10),
            padded("02 00 01 00 00 00 FF", 7),
            vec![],
            vec![0; BLOCK],
            vec![0; 460_799],
            vec![0; 460_801],
        ] {
            assert!(d.link().pixels(&bad).is_err());
            assert!(bus.bulk_writes().is_empty(), "nothing went out");
        }
        for mode in [LcdMode::Off, LcdMode::Device] {
            assert!(d.set_mode(&mode).is_err());
        }
        // Everything a whole session sends, from the opening on.
        d.stop().unwrap();
        d.start().unwrap();
        d.show_frame(&Frame::solid(480, 480, RED)).unwrap();
        d.stop().unwrap();
        let sent = bus.bulk_writes();
        assert_eq!(sent[..2], [(0x02, greeting()), (0x02, info_request())]);
        for (endpoint, data) in sent {
            assert_eq!(endpoint, 0x02);
            let picture = [0, BLOCK, 67_584].contains(&data.len());
            assert!(known.contains(&data) || picture);
        }
    }

    #[test]
    fn only_the_product_with_its_text_is_opened() {
        assert!(is_the_screen(Some("Vk-Copl-08")));
        for other in [None, Some(""), Some("Vk-Copl-09")] {
            assert!(!is_the_screen(other));
        }
        assert!(!SUPPORTED.iter().any(|e| (e.vid, e.pid) == (0x345F, 0x9132)));
    }
}
