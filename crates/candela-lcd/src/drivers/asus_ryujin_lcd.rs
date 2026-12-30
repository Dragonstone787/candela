//! The screens of ASUS's ROG Ryujin II (`0B05:1988`, 320×240) and ROG Ryujin III
//! Extreme (`0B05:1BCB`, 640×480) liquid coolers. Live pictures only; nothing is
//! stored on the cooler.
//!
//! **Experimental**, untested on real hardware. Built from
//! `docs/protocols/asus-ryujin-lcd.md` alone, with `asus-ryujin.md` for where the two
//! differ.
//!
//! - **Messages** are HID reports of 65 bytes with the id EC, on interface 1. The pixels
//!   go to a bulk endpoint of interface 0, three bytes each: blue, green, red.
//! - **Ryujin II:** live mode, announce a picture, send its pixels, and announce the next
//!   one, which shows it. **It answers nothing while pictures stream**, maybe until it
//!   loses power: its coolant and speed readings stop. So this driver waits for no
//!   answer there, and the screens are off until the user turns them on
//!   ([`super::off_at_first`], [`LcdCapabilities::stops_readings`]).
//! - **Ryujin III Extreme:** each picture is announced and sent once the cooler says it
//!   is ready. It keeps answering. One owner's cooler crashed on firmware 0103 with its
//!   fan at full speed, so it takes pictures only from firmware 0104 on.
//! - **Beside the readings.** The cooler's temperature, speeds and pump belong to another
//!   driver. This one claims interface 0 alone and opens the HID interface shared, sends
//!   nothing about pump, fans or readings, and skips answers that aren't to its own
//!   questions.
//! - **Given back by silence.** Without new pictures the cooler shows its own content
//!   again. The command that chooses its animation is left out: whether it replaces a
//!   picture the user stored is open (question 1 of the description).
//!
//! The [`gate`] lets out five messages and nothing else. The Ryujin III's other models
//! (`1AA2`, `1ADA`, `1ADE`) aren't opened: nobody tried live pictures on them.
//!
//! [`LcdCapabilities::stops_readings`]: crate::device::LcdCapabilities::stops_readings

use super::SupportedLcd;
use super::picture_screen::{PictureLink, PictureScreen, Traits, wait_before_opening, write_whole};
use super::thermalright_screens::{Painter, Panel, Pixels};
use crate::clock::{Clock, SystemClock};
use crate::device::{LcdDevice, LcdInfo, LcdShape};
use crate::transport::hid::{HidapiIo, find_again, stable_id};
use crate::transport::usb::{self, NusbBulk};
use crate::transport::{BulkIo, HidIo};
use candela_core::{DeviceError, DeviceResult};
use std::sync::Arc;
use std::time::Duration;

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "asus_ryujin_lcd";

const VID: u16 = 0x0B05;
const HOLDERS: &str = "Armoury Crate or SignalRGB may hold the screen; quit it and retry";
/// The HID collection the messages go to.
const USAGE: (u16, u16) = (0xFF72, 0x00A1);
/// USB's class number for a maker's own interface.
const VENDOR_CLASS: u8 = 0xFF;

const REPORT: usize = 65;
const ID: u8 = 0xEC;
const FIRMWARE: u8 = 0x82;
const READ_MODE: u8 = 0xD0;
const SET_MODE: u8 = 0x51;
const ANNOUNCE: u8 = 0x7F;
const LIVE: u8 = 0x20;
/// An answer's command is its question's without this bit.
const ASKING: u8 = 0x80;

/// The Extreme's first firmware that isn't known to crash on live pictures.
const EXTREME_FIRMWARE: u32 = 104;

/// The Ryujin II's pause after a message, as it answers nothing.
const PAUSE: Duration = Duration::from_millis(100);
const BLOCK: usize = 4096;
/// The Extreme says it is busy: asked again after this, for at most [`BUSY_LIMIT`].
const BUSY_PAUSE: Duration = Duration::from_millis(50);
const BUSY_LIMIT: Duration = Duration::from_secs(2);
const ANSWER_WAIT: Duration = Duration::from_secs(2);
/// The Ryujin II may have gone silent before Candela started.
const FIRMWARE_WAIT: Duration = Duration::from_secs(1);
/// Not opened more often than this.
const OPEN_GAP: Duration = Duration::from_secs(5);
/// Waiting reports dropped at a time.
const DRAIN_MAX: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Model {
    Two,
    Extreme,
}

const fn entry(pid: u16, name: &'static str) -> SupportedLcd {
    SupportedLcd {
        driver: DRIVER,
        vendor: "ASUS",
        name,
        vid: VID,
        pid,
        hid_interface: Some(1),
        usb_bulk: false,
        experimental: true,
    }
}

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedLcd] = &[
    entry(0x1988, "ROG Ryujin II screen"),
    entry(0x1BCB, "ROG Ryujin III Extreme screen"),
];

impl Model {
    fn of(pid: u16) -> Option<Self> {
        match pid {
            0x1988 => Some(Model::Two),
            0x1BCB => Some(Model::Extreme),
            _ => None,
        }
    }

    fn panel(self) -> Panel {
        match self {
            // Mounted on its side: drawn upright, sent turned.
            Model::Two => Panel::new("", (240, 320), Pixels::Bgr888, 90),
            Model::Extreme => Panel::new("", (640, 480), Pixels::Bgr888, 0),
        }
    }

    fn endpoint(self) -> u8 {
        match self {
            Model::Two => 0x01,
            Model::Extreme => 0x02,
        }
    }

    fn picture_len(self) -> u32 {
        match self {
            Model::Two => 320 * 240 * 3,
            Model::Extreme => 640 * 480 * 3,
        }
    }

    fn traits(self) -> Traits {
        let common = Traits {
            max_fps: 20.0,
            default_fps: 10.0,
            repeat: Duration::from_millis(750),
            tick: Duration::from_millis(250),
            has_device_mode: true,
            can_turn_off: false,
            stops_readings: true,
            notes: &[
                "While pictures stream, the cooler gives no coolant and speed readings, maybe \
                 until its power is cut.",
                "Quit Armoury Crate and SignalRGB first: they use the same screen.",
            ],
        };
        match self {
            Model::Two => common,
            Model::Extreme => Traits {
                max_fps: 8.0,
                default_fps: 5.0,
                stops_readings: false,
                notes: &[
                    "Needs the cooler's firmware 0104 or newer (Armoury Crate updates it): 0103 \
                     crashed on live pictures, with the fan at full speed.",
                    "Quit Armoury Crate and SignalRGB first: they use the same screen.",
                ],
                ..common
            },
        }
    }
}

fn report(bytes: &[u8]) -> [u8; REPORT] {
    let mut r = [0; REPORT];
    r[0] = ID;
    r[1..1 + bytes.len()].copy_from_slice(bytes);
    r
}

/// Enters the live mode with the mode's two parameters.
fn live(p: [u8; 2]) -> [u8; REPORT] {
    report(&[SET_MODE, LIVE, p[0], p[1]])
}

fn announce(len: u32) -> [u8; REPORT] {
    let n = len.to_le_bytes();
    report(&[ANNOUNCE, 0x03, n[0], n[1], n[2], n[3]])
}

/// The allow-list for `model`'s HID interface: whole reports. Everything about the pump,
/// the fans, stored pictures, other modes and brightness is refused.
fn gate(model: Model, r: &[u8]) -> Result<(), String> {
    let known = r.len() == REPORT
        && (r == report(&[FIRMWARE])
            || r == announce(model.picture_len())
            || match model {
                Model::Two => r == live([0, 0]),
                Model::Extreme => r == report(&[READ_MODE]) || r == live([r[3], r[4]]),
            });
    known
        .then_some(())
        .ok_or_else(|| "not one of the screen's messages Candela sends".into())
}

/// The number behind the last dash of a firmware text such as AURJ3-S5F9-0104.
fn firmware_number(text: &str) -> Option<u32> {
    text.strip_prefix("AURJ3-")?
        .rsplit('-')
        .next()?
        .parse()
        .ok()
}

struct Parts {
    hid: Box<dyn HidIo>,
    bulk: Box<dyn BulkIo>,
}

type Opener = Box<dyn FnMut() -> DeviceResult<Parts> + Send>;

/// The way to one cooler's screen.
struct Link {
    model: Model,
    /// The screen's id, for [`wait_before_opening`].
    id: String,
    opener: Opener,
    clock: Arc<dyn Clock>,
    parts: Option<Parts>,
    firmware: Option<String>,
    /// Another program switched the Extreme's screen to something else.
    taken: bool,
}

impl Link {
    fn new(model: Model, id: String, opener: Opener, clock: Arc<dyn Clock>) -> Self {
        Self {
            model,
            id,
            opener,
            clock,
            parts: None,
            firmware: None,
            taken: false,
        }
    }

    fn parts(&mut self) -> DeviceResult<&mut Parts> {
        self.parts.as_mut().ok_or(DeviceError::Disconnected)
    }

    /// The only way a report reaches the cooler.
    fn tell(&mut self, r: &[u8]) -> DeviceResult<()> {
        gate(self.model, r).map_err(|why| {
            DeviceError::Protocol(format!(
                "refusing to send {:02x?}: {why}",
                &r[..r.len().min(8)]
            ))
        })?;
        self.parts()?.hid.write(r)
    }

    /// Sends a question and waits for its own answer; what came before, and what other
    /// programs asked for, is dropped.
    fn ask(&mut self, r: &[u8], wait: Duration) -> DeviceResult<[u8; REPORT]> {
        let mut buf = [0; REPORT];
        let hid = &mut self.parts()?.hid;
        for _ in 0..DRAIN_MAX {
            match hid.read(&mut buf, Duration::ZERO) {
                Ok(_) => {}
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            }
        }
        self.tell(r)?;
        let clock = Arc::clone(&self.clock);
        let end = clock.now() + wait;
        let hid = &mut self.parts()?.hid;
        loop {
            let left = end.saturating_duration_since(clock.now());
            if left.is_zero() {
                return Err(DeviceError::Timeout);
            }
            buf = [0; REPORT];
            hid.read(&mut buf, left)?;
            if buf[..2] == [ID, r[1] & !ASKING] {
                return Ok(buf);
            }
        }
    }

    fn ask_firmware(&mut self) -> DeviceResult<String> {
        let wait = match self.model {
            Model::Two => FIRMWARE_WAIT,
            Model::Extreme => ANSWER_WAIT,
        };
        let answer = self.ask(&report(&[FIRMWARE]), wait)?;
        let text = answer[3..18].iter().take_while(|b| b.is_ascii_graphic());
        Ok(text.map(|&b| char::from(b)).collect())
    }

    /// The Extreme: what the screen shows now, with its two parameters.
    fn read_mode(&mut self) -> DeviceResult<(u8, [u8; 2])> {
        let answer = self.ask(&report(&[READ_MODE]), ANSWER_WAIT)?;
        Ok((answer[5], [answer[6], answer[7]]))
    }

    /// The Extreme: announces a picture until the cooler is ready for it.
    fn get_ready(&mut self) -> DeviceResult<()> {
        let len = self.model.picture_len();
        let end = self.clock.now() + BUSY_LIMIT;
        loop {
            let answer = self.ask(&announce(len), ANSWER_WAIT)?;
            match answer[2] {
                0x00 if answer[3..7] == len.to_le_bytes() => return Ok(()),
                0x02 if self.clock.now() < end => self.clock.sleep(BUSY_PAUSE),
                0x02 => return Err(DeviceError::Timeout),
                _ => {
                    return Err(DeviceError::Protocol(format!(
                        "the cooler answered the picture's announcement with {:02x?}",
                        &answer[..8]
                    )));
                }
            }
        }
    }

    fn pixels(&mut self, payload: &[u8]) -> DeviceResult<()> {
        let model = self.model;
        model
            .panel()
            .check_payload(payload)
            .map_err(DeviceError::Protocol)?;
        let bulk = self.parts()?.bulk.as_mut();
        let (block, wait) = match model {
            Model::Two => (BLOCK, Duration::from_secs(3)),
            Model::Extreme => (payload.len(), Duration::from_secs(10)),
        };
        for data in payload.chunks(block) {
            write_whole(bulk, model.endpoint(), data, wait)?;
        }
        Ok(())
    }
}

impl PictureLink for Link {
    fn open(&mut self) -> DeviceResult<()> {
        self.close();
        self.taken = false;
        wait_before_opening(&self.id, OPEN_GAP, self.clock.as_ref());
        self.parts = Some((self.opener)()?);
        match (self.model, self.ask_firmware()) {
            (_, Err(DeviceError::Disconnected)) => Err(DeviceError::Disconnected),
            (Model::Two, found) => {
                self.firmware = found.ok().filter(|t| !t.is_empty());
                Ok(())
            }
            (Model::Extreme, Ok(text)) => {
                if firmware_number(&text).is_none_or(|n| n < EXTREME_FIRMWARE) {
                    self.close();
                    return Err(DeviceError::Unsupported(format!(
                        "the cooler's firmware is {text:?}; Candela sends pictures from \
                         AURJ3-S5F9-0104 on (Armoury Crate updates it)"
                    )));
                }
                self.firmware = Some(text);
                Ok(())
            }
            (Model::Extreme, Err(e)) => {
                self.close();
                Err(DeviceError::Io(format!(
                    "the cooler didn't tell its firmware version ({e})"
                )))
            }
        }
    }

    fn begin(&mut self) -> DeviceResult<()> {
        self.taken = false;
        match self.model {
            Model::Two => {
                self.tell(&live([0, 0]))?;
                self.clock.sleep(PAUSE);
                self.tell(&announce(self.model.picture_len()))?;
                self.clock.sleep(PAUSE);
            }
            Model::Extreme => {
                let (mode, parameters) = self.read_mode()?;
                if mode != LIVE {
                    self.tell(&live(parameters))?;
                }
            }
        }
        Ok(())
    }

    fn show(&mut self, payload: &[u8]) -> DeviceResult<()> {
        match self.model {
            Model::Two => {
                self.pixels(payload)?;
                // Shows this picture, and announces the next.
                self.tell(&announce(self.model.picture_len()))
            }
            Model::Extreme => {
                let Err(e) = self.get_ready() else {
                    return self.pixels(payload);
                };
                if matches!(e, DeviceError::Disconnected) {
                    return Err(e);
                }
                // Another program may have switched the screen.
                match self.read_mode() {
                    Ok((LIVE, _)) => Err(e),
                    Ok(_) => {
                        self.taken = true;
                        Err(DeviceError::Io(format!(
                            "another program took the screen ({HOLDERS})"
                        )))
                    }
                    // Silent: opened afresh.
                    Err(_) => Err(DeviceError::Disconnected),
                }
            }
        }
    }

    fn still_live(&self) -> bool {
        !self.taken
    }

    fn firmware(&self) -> Option<String> {
        self.firmware.clone()
    }

    fn close(&mut self) {
        self.parts = None;
    }
}

/// Whether this is the collection the messages go to, the only one opened.
pub fn admits(info: &hidapi::DeviceInfo) -> bool {
    (info.usage_page(), info.usage()) == USAGE
}

/// The picture interface of the cooler with these ids: with two of a model, the one with
/// the serial number of the HID interface.
fn picture_interface(
    entry: &SupportedLcd,
    model: Model,
    serial: Option<&str>,
) -> DeviceResult<NusbBulk> {
    let mut found = usb::list(&[(entry.vid, entry.pid)])?;
    if found.len() > 1 {
        found.retain(|d| serial.is_some() && d.serial_number() == serial);
    }
    if found.len() > 1 {
        return Err(DeviceError::Io(
            "two coolers of this model can't be told apart".into(),
        ));
    }
    let dev = found.pop().ok_or(DeviceError::Disconnected)?;
    // Interface 0 alone: the HID interface stays free for the cooler's readings.
    let bulk = NusbBulk::open(dev, 0, false, &[], HOLDERS)?;
    let shape = bulk.shape()?;
    if shape.class != VENDOR_CLASS || !shape.has(model.endpoint()) {
        return Err(DeviceError::Unsupported(format!(
            "not the USB interface Candela knows for this screen: {shape:02x?}"
        )));
    }
    Ok(bulk)
}

/// Lists a matched screen. Nothing is opened or sent before it is started.
pub fn open(
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let model = Model::of(entry.pid)
        .filter(|_| admits(info))
        .ok_or_else(|| DeviceError::Unsupported(format!("{:04x}:{:04x}", entry.vid, entry.pid)))?;
    let id = stable_id(DRIVER, info);
    let serial = info
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let (wanted, wanted_serial) = (id.clone(), serial.clone());
    let opener = move || {
        let (api, found) =
            find_again(|d| entry.matches_hid(d) && admits(d) && stable_id(DRIVER, d) == wanted)?;
        Ok(Parts {
            hid: Box::new(HidapiIo::open(&api, &found, HOLDERS)?),
            bulk: Box::new(picture_interface(entry, model, wanted_serial.as_deref())?),
        })
    };
    let lcd = LcdInfo {
        id: id.clone(),
        name: entry.name.into(),
        vendor: entry.vendor.into(),
        driver: DRIVER.into(),
        location: info.path().to_string_lossy().into_owned(),
        serial,
        firmware: None,
        width: 0,
        height: 0,
        shape: LcdShape::Rectangle,
    };
    let clock = Arc::new(SystemClock);
    let link = Link::new(model, id, Box::new(opener), clock.clone());
    Ok(Box::new(PictureScreen::new(
        lcd,
        link,
        Painter::new(model.panel()),
        model.traits(),
        clock,
    )))
}

#[cfg(test)]
mod tests {
    use super::super::picture_screen::{padded, test_info};
    use super::*;
    use crate::device::LcdMode;
    use crate::frame::Frame;
    use crate::transport::mock::{Event, Fail, MockBus, Reply};
    use std::sync::Mutex;

    const RED: [u8; 3] = [255, 0, 0];

    fn sent(text: &str) -> Vec<u8> {
        padded(text, REPORT)
    }

    fn screen(bus: &MockBus, model: Model) -> PictureScreen<Link> {
        let opened = bus.clone();
        let opener = move || {
            Ok(Parts {
                hid: Box::new(opened.hid()),
                bulk: Box::new(opened.bulk()),
            })
        };
        let info = test_info(DRIVER);
        let link = Link::new(model, info.id.clone(), Box::new(opener), bus.clock());
        let painter = Painter::new(model.panel());
        PictureScreen::new(info, link, painter, model.traits(), bus.clock())
    }

    /// What an Extreme does: its mode, how often it is still busy, its firmware.
    struct Extreme {
        mode: [u8; 3],
        busy: u32,
        firmware: &'static str,
    }

    fn extreme(bus: &MockBus, firmware: &'static str, mode: [u8; 3]) -> Arc<Mutex<Extreme>> {
        let state = Arc::new(Mutex::new(Extreme {
            mode,
            busy: 0,
            firmware,
        }));
        let cooler = Arc::clone(&state);
        bus.respond(move |e| {
            let Event::HidWrite(r) = e else {
                return vec![];
            };
            let mut s = cooler.lock().unwrap();
            let mut a = vec![0; REPORT];
            (a[0], a[1]) = (ID, r[1] & 0x7F);
            match r[1] {
                0x82 => a[3..3 + s.firmware.len()].copy_from_slice(s.firmware.as_bytes()),
                0xD0 => a[5..8].copy_from_slice(&s.mode),
                0x51 => s.mode = [r[2], r[3], r[4]],
                0x7F if s.busy > 0 => {
                    s.busy -= 1;
                    (a[1], a[2]) = (0x7F, 2);
                }
                0x7F => {
                    a[1] = 0x7F;
                    a[3..7].copy_from_slice(&r[3..7]);
                }
                _ => return vec![],
            }
            // Another program's answer first: the cooler's readings.
            vec![Reply::Hid(sent("EC 19 00 00 00 24 03")), Reply::Hid(a)]
        });
        state
    }

    #[test]
    fn the_ryujin_ii_streams_without_waiting_for_an_answer() {
        let bus = MockBus::new();
        let mut d = screen(&bus, Model::Two);
        assert_eq!((d.info().width, d.info().height), (240, 320));
        d.start().unwrap();
        assert_eq!(bus.hid_writes(), [sent("EC 82")]);
        bus.clear_events();
        d.set_mode(&LcdMode::Live).unwrap();
        // Golden packet 1.
        let (go, next) = (sent("EC 51 20 00 00"), sent("EC 7F 03 00 84 03 00"));
        assert_eq!(
            bus.events(),
            [
                Event::HidWrite(go),
                Event::Sleep(PAUSE),
                Event::HidWrite(next.clone()),
                Event::Sleep(PAUSE),
            ]
        );
        // Golden packet 2, twice.
        for _ in 0..2 {
            bus.clear_events();
            d.show_frame(&Frame::solid(240, 320, RED)).unwrap();
            let writes = bus.bulk_writes();
            let lens: Vec<usize> = writes.iter().map(|w| w.1.len()).collect();
            assert_eq!(lens, [vec![4096; 56], vec![1024]].concat());
            assert!(writes.iter().all(|w| w.0 == 0x01));
            let all: Vec<u8> = writes.into_iter().flat_map(|w| w.1).collect();
            assert_eq!(all, [0, 0, 255].repeat(76_800));
            assert_eq!(bus.events().last(), Some(&Event::HidWrite(next.clone())));
            assert_eq!(bus.hid_writes().len(), 1);
            let read = |e: &Event| matches!(e, Event::HidRead { .. } | Event::BulkRead { .. });
            assert!(!bus.events().iter().any(read), "no answer is waited for");
        }
        // A still picture again at least once a second; the end says nothing.
        bus.clear_events();
        for _ in 0..4 {
            bus.clock().sleep(Duration::from_millis(250));
            d.keepalive().unwrap();
        }
        assert_eq!(bus.hid_writes().len(), 1);
        bus.clear_events();
        d.set_mode(&LcdMode::Device).unwrap();
        d.stop().unwrap();
        assert!(bus.events().is_empty());
        assert!(d.capabilities().stops_readings);
    }

    #[test]
    fn the_upright_picture_is_turned_on_its_side() {
        // 270 degrees counter-clockwise: the top left corner goes to the top right.
        let mut rgba = Frame::solid(240, 320, [0, 0, 0]).into_rgba();
        rgba[..3].fill(255);
        let frame = Frame::from_rgba(240, 320, rgba).unwrap();
        let out = Painter::new(Model::Two.panel()).payload(&frame).unwrap();
        assert_eq!(out[319 * 3..320 * 3], [255; 3]);
        assert_eq!(out.iter().filter(|&&b| b != 0).count(), 3);
    }

    #[test]
    fn the_extreme_keeps_its_parameters_and_waits_until_it_is_ready() {
        for (mode, go) in [
            // Golden packets 3 and 4.
            ([0x14, 0, 0], Some("EC 51 20 00 00")),
            ([0x10, 1, 3], Some("EC 51 20 01 03")),
            // It is live already.
            ([0x20, 1, 3], None),
        ] {
            let bus = MockBus::new();
            let cooler = extreme(&bus, "AURJ3-S5F9-0104", mode);
            let mut d = screen(&bus, Model::Extreme);
            d.start().unwrap();
            assert_eq!(d.info().firmware.as_deref(), Some("AURJ3-S5F9-0104"));
            bus.clear_events();
            d.set_mode(&LcdMode::Live).unwrap();
            let mut expected = vec![sent("EC D0")];
            expected.extend(go.map(sent));
            assert_eq!(bus.hid_writes(), expected);
            // Golden packet 5: busy once.
            bus.clear_events();
            cooler.lock().unwrap().busy = 1;
            // A late answer to something earlier must not count.
            bus.push_hid(sent("EC 7F 00 00 10 0E 00"));
            d.show_frame(&Frame::solid(640, 480, RED)).unwrap();
            let next = sent("EC 7F 03 00 10 0E 00");
            assert_eq!(bus.hid_writes(), [next.clone(), next]);
            assert_eq!(bus.sleeps(), [BUSY_PAUSE]);
            let pixels = [0, 0, 255].repeat(307_200);
            assert_eq!(bus.bulk_writes(), [(0x02, pixels)]);
        }
    }

    #[test]
    fn the_extreme_isnt_driven_on_old_or_unknown_firmware() {
        for firmware in ["AURJ3-S5F9-0103", "AURJ2-S750-0108", "", "AURJ3-S5F9"] {
            let bus = MockBus::new();
            extreme(&bus, firmware, [0x14, 0, 0]);
            let mut d = screen(&bus, Model::Extreme);
            assert!(d.start().is_err(), "{firmware}");
            assert_eq!(bus.hid_writes(), [sent("EC 82")]);
            assert!(d.show_frame(&Frame::solid(640, 480, RED)).is_err());
            assert!(bus.bulk_writes().is_empty());
        }
        assert_eq!(firmware_number("AURJ3-S5F9-0110"), Some(110));
        // Silent.
        let bus = MockBus::new();
        assert!(screen(&bus, Model::Extreme).start().is_err());
        assert_eq!(bus.hid_writes().len(), 1);
    }

    #[test]
    fn an_extreme_another_program_took_is_left_alone() {
        let bus = MockBus::new();
        let cooler = extreme(&bus, "AURJ3-S5F9-0104", [0x14, 0, 0]);
        let mut d = screen(&bus, Model::Extreme);
        d.start().unwrap();
        let frame = Frame::solid(640, 480, RED);
        d.show_frame(&frame).unwrap();
        bus.clear_events();
        {
            let mut s = cooler.lock().unwrap();
            (s.mode, s.busy) = ([0x10, 0, 0], u32::MAX);
        }
        let e = d.show_frame(&frame).unwrap_err();
        assert!(e.to_string().contains("Armoury Crate"), "{e}");
        assert_eq!(d.mode(), None);
        assert!(bus.elapsed() < Duration::from_secs(5));
        assert!(bus.bulk_writes().is_empty());
        assert!(!bus.hid_writes().contains(&sent("EC 51 20 00 00")));
        // Busy, but still ours: tried again later.
        let mut d = screen(&bus, Model::Extreme);
        d.start().unwrap();
        d.set_mode(&LcdMode::Live).unwrap();
        let e = d.show_frame(&frame).unwrap_err();
        assert!(matches!(e, DeviceError::Timeout));
        assert_eq!(d.mode(), Some(LcdMode::Live));
        // Silent: opened afresh.
        bus.respond(|_| vec![]);
        let e = d.show_frame(&frame).unwrap_err();
        assert!(matches!(e, DeviceError::Disconnected));
    }

    #[test]
    fn a_failed_write_and_a_wake_open_the_cooler_afresh() {
        let bus = MockBus::new();
        let mut d = screen(&bus, Model::Two);
        d.start().unwrap();
        let frame = Frame::solid(240, 320, RED);
        d.show_frame(&frame).unwrap();
        bus.fail_bulk_writes(1, Fail::Short(5));
        assert!(matches!(
            d.show_frame(&frame),
            Err(DeviceError::Disconnected)
        ));
        bus.clear_events();
        d.start().unwrap();
        d.show_frame(&frame).unwrap();
        assert_eq!(
            bus.hid_writes()[..2],
            [sent("EC 82"), sent("EC 51 20 00 00")]
        );
        // Not again within 5 s.
        let t = bus.elapsed();
        d.start().unwrap();
        assert!(bus.elapsed() - t >= Duration::from_secs(4));
    }

    #[test]
    fn nothing_but_the_five_messages_passes() {
        for model in [Model::Two, Model::Extreme] {
            let len = model.picture_len().to_le_bytes();
            let bus = MockBus::new();
            let mut d = screen(&bus, model);
            let link = d.link();
            link.parts = Some(Parts {
                hid: Box::new(bus.hid()),
                bulk: Box::new(bus.bulk()),
            });
            for command in 0..=255u8 {
                for value in 0..=255u8 {
                    let mut r = report(&[command, value]);
                    let ok = |r: &[u8]| match (r[1], r[2]) {
                        (FIRMWARE, 0) => r[3..].iter().all(|&b| b == 0),
                        (READ_MODE, 0) => model == Model::Extreme && r[3..].iter().all(|&b| b == 0),
                        (SET_MODE, LIVE) => {
                            (model == Model::Extreme || r[3..5] == [0, 0])
                                && r[5..].iter().all(|&b| b == 0)
                        }
                        (ANNOUNCE, 3) => r[3..7] == len && r[7..].iter().all(|&b| b == 0),
                        _ => false,
                    };
                    for at in [2, 3, 4, 6, 64] {
                        for b in [0, 1, 0x64] {
                            let before = std::mem::replace(&mut r[at], b);
                            assert_eq!(link.tell(&r).is_ok(), ok(&r), "{:02x?}", &r[..8]);
                            r[at] = before;
                        }
                    }
                    assert!(link.tell(&r[..64]).is_err());
                }
            }
            // Pump and fans, stored pictures, the own animation, brightness.
            bus.clear_events();
            for text in [
                "EC 1A 01 3C 32",
                "EC 21 00 00 80",
                "EC 71",
                "EC 72 01",
                "EC 73 00",
                "EC F1",
                "EC 7F 02 00 10 0E 00",
                "EC 5D",
                "EC 60",
                "EC 52 02",
                "EC 53 00",
                "EC 51 10 01",
                "EC 51 14 00 00",
                "EC 51 21",
                "EC 5C 64",
                "EC 99",
            ] {
                assert!(link.tell(&sent(text)).is_err(), "{text}");
            }
            assert!(link.pixels(&[0; 4096]).is_err());
            assert!(bus.events().is_empty(), "nothing went out");
        }
    }

    #[test]
    fn only_the_two_models_are_opened() {
        for pid in [0x1AA2, 0x1ADA, 0x1ADE, 0x18AE, 0x1C83] {
            assert_eq!(Model::of(pid), None);
        }
        assert!(SUPPORTED.iter().all(|e| Model::of(e.pid).is_some()));
        assert!(super::super::off_at_first(DRIVER));
    }
}
