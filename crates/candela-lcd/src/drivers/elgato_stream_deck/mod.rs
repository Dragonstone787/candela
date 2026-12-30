//! Elgato Stream Decks as LCD screens: the 15-key decks (the first one of 2017, Stream
//! Deck 2019, MK.2 and the 15-key modules), the 32-key ones (XL and Module 32), the
//! 6-key ones (Mini and Module 6), the Neo, the + and the + XL.
//!
//! **Experimental**, untested on real hardware. Built from the protocol description
//! `docs/protocols/elgato-stream-deck.md` alone. The Studio, the Pedal, the Network
//! Dock and Corsair's Galleon 100 SD aren't opened.
//!
//! - **One picture seen through the keys.** A frame has the size of the whole screen
//!   under the keys. The driver cuts out each key's square, turns it as the model
//!   needs and sends it: a JPEG, or a BMP on the 6-key family. So a picture runs on
//!   behind the case between the keys. The + and + XL's touch strip and the Neo's
//!   info bar are cut out of the same frame, and the Neo's two touch points get the
//!   average colour of theirs.
//! - **The first model of 2017** (part 4.7) takes each key's 72×72 BMP in two
//!   8191-byte reports, its rows mirrored and its keys numbered from the right of each
//!   row, and its own picture only 50 ms after the last key's. One user saw the top
//!   half of its pictures shifted (question 16): a check on hardware.
//! - **Only what changed.** A deck keeps every key's last picture, so a key goes out
//!   only when its square changed, and a still picture sends nothing at all.
//! - **Untouched until turned on.** Most owners run Elgato's own app. A deck is off in
//!   Candela until the user turns it on ([`super::off_at_first`]), and listing it only
//!   reads the system's device list: [`open`] opens nothing, [`LcdDevice::start`] does,
//!   and [`LcdDevice::stop`] closes it again.
//! - **Hand-back.** Stopping shows the deck's own start-up picture (`03 02`, or
//!   `0B 63 00` on the 6-key family), with the backlight on.
//! - **Nothing is stored.** The [`gate`] refuses everything but pictures, the
//!   brightness, the hand-back and the touch points' colours. No source says whether a
//!   deck keeps the brightness (open question 5), so it goes out only when the user set
//!   one or turns the screen off or on, and after the PC slept.
//! - **Keys, dials and touches** arrive as input reports nobody has to read. Here they
//!   are only taken off the queue now and then, which also tells when a deck showing a
//!   still picture was unplugged. Candela's hotkeys read them through a handle of their
//!   own ([`keys`]).

mod gate;
pub mod keys;
mod messages;
mod models;
#[cfg(test)]
mod tests;

use super::SupportedLcd;
use crate::clock::{Clock, SystemClock};
use crate::device::{
    FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
use crate::encode::{JpegEncoder, JpegSettings, Subsampling};
use crate::frame::{Fit, Frame};
use crate::transport::hid::{open_error, stable_id};
use candela_core::{DeviceError, DeviceResult};
use candela_drivers::hid_util::{self, HidIo};
use gate::Gate;
use models::{Area, Extra, Generation, Model};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "elgato_stream_deck";

const HOLDERS: &str =
    "Elgato's Stream Deck app or another program may hold the Stream Deck; quit it and retry";
/// Question 16 of the description.
const ORIGINAL_NOTE: &str = "Untested on this first model of 2017: tell us if the top half of a \
     key's picture looks shifted.";

const fn entry(pid: u16, name: &'static str) -> SupportedLcd {
    SupportedLcd {
        driver: DRIVER,
        vendor: "Elgato",
        name,
        vid: 0x0FD9,
        pid,
        hid_interface: None,
        usb_bulk: false,
        experimental: true,
    }
}

/// Devices handled by this driver (sections 2 and 4.7 of the description).
pub const SUPPORTED: &[SupportedLcd] = &[
    entry(0x006D, "Stream Deck (2019)"),
    entry(0x0080, "Stream Deck MK.2"),
    entry(0x00A5, "Stream Deck MK.2 (scissor keys)"),
    entry(0x00B9, "Stream Deck Module 15"),
    entry(0x00E4, "Stream Deck Module 15 (scissor keys)"),
    entry(0x0060, "Stream Deck (2017)"),
    entry(0x006C, "Stream Deck XL"),
    entry(0x008F, "Stream Deck XL (2022)"),
    entry(0x00BA, "Stream Deck Module 32"),
    entry(0x009A, "Stream Deck Neo"),
    entry(0x0084, "Stream Deck +"),
    entry(0x00C6, "Stream Deck + XL"),
    entry(0x0063, "Stream Deck Mini"),
    entry(0x0090, "Stream Deck Mini (2022)"),
    entry(0x00B3, "Stream Deck Mini Discord Edition"),
    entry(0x00B8, "Stream Deck Module 6"),
];

/// The description's suggestions, not yet measured on hardware (section 8).
const MAX_FPS: f32 = 15.0;
const DEFAULT_FPS: f32 = 5.0;
/// The pause after every feature report (section 8).
const AFTER_SETTING: Duration = Duration::from_millis(1);
/// At most about ten brightness changes a second (section 8).
const BRIGHTNESS_GAP: Duration = Duration::from_millis(100);
/// On the first model, between the last key's picture and its own (part 4.7): without
/// it a key's picture can land on top.
const ORIGINAL_HAND_BACK: Duration = Duration::from_millis(50);
/// The backlight after "off" when the user never set a brightness: the deck can't tell
/// the one it had (open question 15).
const VISIBLE: u8 = 70;
const KEEPALIVE_MS: u32 = 1000;
/// Input reports taken off the queue at a time.
const INPUTS: usize = 64;
const INPUT_LEN: usize = 512;

/// Baseline JPEGs in full colour (4:2:0 smears on such small pictures), of at most two
/// bytes per pixel: the largest a deck takes isn't known (open question 12).
fn jpeg_for(area: Area) -> JpegEncoder {
    JpegEncoder::new(JpegSettings {
        quality: 90,
        subsampling: Subsampling::S444,
        jfif_component_ids: true,
        max_bytes: Some((area.w * area.h * 2) as usize),
    })
}

/// An open deck: the only way to it, through the [`Gate`].
struct Link {
    io: Box<dyn HidIo>,
    gate: Gate,
    clock: Arc<dyn Clock>,
    /// When the last picture report went out.
    pictured: Option<Instant>,
}

impl Link {
    /// Sends one whole picture.
    fn picture(&mut self, reports: &[Vec<u8>]) -> DeviceResult<()> {
        for r in reports {
            let sent = self
                .gate
                .picture(r)
                .map_err(DeviceError::Protocol)
                .and_then(|()| self.io.write(r));
            self.pictured = Some(self.clock.now());
            if let Err(e) = sent {
                self.gate.broken_off();
                return Err(e);
            }
        }
        Ok(())
    }

    fn setting(&mut self, report: &[u8]) -> DeviceResult<()> {
        self.gate.setting(report).map_err(DeviceError::Protocol)?;
        let sent = self.io.send_feature_report(report);
        self.clock.sleep(AFTER_SETTING);
        sent
    }

    /// Reads feature report `id` into `len` bytes; an answer about something else is
    /// an error.
    fn read(&mut self, id: u8, len: usize) -> DeviceResult<Vec<u8>> {
        self.gate.read(id, len).map_err(DeviceError::Protocol)?;
        let mut buf = vec![0u8; len];
        buf[0] = id;
        let read = self.io.get_feature_report(&mut buf);
        self.clock.sleep(AFTER_SETTING);
        buf.truncate(read?);
        if buf.first() != Some(&id) {
            return Err(DeviceError::Protocol(format!(
                "no answer to report {id:02X}"
            )));
        }
        Ok(buf)
    }

    /// A text of a generation 1 deck: from byte 5, at most `max` characters. Some
    /// Minis on Windows refuse one of the two lengths.
    fn read_text(&mut self, id: u8, max: usize) -> DeviceResult<Option<String>> {
        let reply = match self.read(id, messages::SETTING_TWO) {
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(_) => self.read(id, messages::SETTING_ONE)?,
            Ok(reply) => reply,
        };
        let end = reply.len().min(5 + max);
        Ok(reply.get(5..end).and_then(messages::text))
    }

    /// A text of the first model: a 17-byte report, the text from byte 5 (part 4.7).
    fn read_short_text(&mut self, id: u8) -> DeviceResult<Option<String>> {
        let reply = self.read(id, messages::SETTING_ONE)?;
        Ok(reply.get(5..).and_then(messages::text))
    }

    fn serial(&mut self, generation: Generation) -> DeviceResult<Option<String>> {
        match generation {
            Generation::Original => self.read_short_text(messages::SERIAL_ONE),
            Generation::One => self.read_text(messages::SERIAL_ONE, 14),
            Generation::Two => {
                let reply = self.read(messages::SERIAL_TWO, messages::SETTING_TWO)?;
                Ok(match reply.get(1) {
                    Some(&len @ (12 | 14)) => {
                        reply.get(2..2 + usize::from(len)).and_then(messages::text)
                    }
                    _ => None,
                })
            }
        }
    }

    fn firmware(&mut self, generation: Generation) -> DeviceResult<Option<String>> {
        match generation {
            Generation::Original => self.read_short_text(messages::FIRMWARE_ONE_OLD),
            Generation::One => match self.read_text(messages::FIRMWARE_ONE, 12) {
                Ok(Some(version)) => Ok(Some(version)),
                Err(DeviceError::Disconnected) => Err(DeviceError::Disconnected),
                _ => self.read_text(messages::FIRMWARE_ONE_OLD, 12),
            },
            Generation::Two => {
                let reply = self.read(messages::FIRMWARE_TWO, messages::SETTING_TWO)?;
                Ok(match reply.get(1) {
                    Some(0x0C) => reply.get(6..14).and_then(messages::text),
                    _ => None,
                })
            }
        }
    }

    /// Takes waiting input reports off the queue. Fails when the deck is gone.
    fn drain(&mut self) -> DeviceResult<()> {
        let mut buf = [0u8; INPUT_LEN];
        for _ in 0..INPUTS {
            match self.io.read_timeout(&mut buf, 1) {
                Ok(0) | Err(DeviceError::Timeout) => break,
                Ok(_) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

/// What the deck told, or nothing: it is only for the device list, and a deck that
/// doesn't tell is driven all the same. Only a deck that is gone is an error.
fn told(
    name: &str,
    what: &str,
    read: DeviceResult<Option<String>>,
) -> DeviceResult<Option<String>> {
    match read {
        Err(DeviceError::Disconnected) => Err(DeviceError::Disconnected),
        Err(e) => {
            tracing::debug!("{name}: {what}: {e}");
            Ok(None)
        }
        told => told,
    }
}

type Opener = Box<dyn FnMut() -> DeviceResult<Box<dyn HidIo>> + Send>;

/// A Stream Deck: only listed until it is started, then open.
pub struct StreamDeck {
    info: LcdInfo,
    model: &'static Model,
    opener: Opener,
    clock: Arc<dyn Clock>,
    link: Option<Link>,
    mode: Option<LcdMode>,
    /// The user's brightness, once there is one.
    brightness: Option<u8>,
    /// The brightness last sent since the deck was opened, and when.
    sent_brightness: Option<(u8, Instant)>,
    /// Candela last set the backlight to 0.
    dark: bool,
    key_jpeg: JpegEncoder,
    extra_jpeg: Option<JpegEncoder>,
    /// What each key shows, then the strip or info bar: upright, `None` if unknown.
    shown: Vec<Option<Frame>>,
    points_shown: [Option<[u8; 3]>; 2],
}

impl StreamDeck {
    fn new(info: LcdInfo, model: &'static Model, opener: Opener, clock: Arc<dyn Clock>) -> Self {
        let extra_jpeg = match model.extra {
            Extra::Nothing => None,
            Extra::Strip { area, .. } | Extra::InfoBar { area, .. } => Some(jpeg_for(area)),
        };
        Self {
            info,
            model,
            opener,
            clock,
            link: None,
            mode: None,
            brightness: None,
            sent_brightness: None,
            dark: false,
            key_jpeg: jpeg_for(model.key_area(0)),
            extra_jpeg,
            shown: vec![None; model.keys() + 1],
            points_shown: [None; 2],
        }
    }

    fn link(&mut self) -> DeviceResult<&mut Link> {
        self.link
            .as_mut()
            .ok_or_else(|| DeviceError::Protocol("the Stream Deck isn't started".into()))
    }

    /// Nothing is known about what the deck shows.
    fn forget_pictures(&mut self) {
        self.shown.fill(None);
        self.points_shown = [None; 2];
    }

    fn send_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        if let Some((sent, at)) = self.sent_brightness {
            if sent == percent {
                return Ok(());
            }
            let since = self.clock.now().saturating_duration_since(at);
            self.clock.sleep(BRIGHTNESS_GAP.saturating_sub(since));
        }
        self.sent_brightness = None;
        let report = messages::brightness(self.model.generation, percent);
        self.link()?.setting(&report)?;
        self.sent_brightness = Some((percent, self.clock.now()));
        self.dark = percent == 0;
        Ok(())
    }

    /// Lights a deck Candela darkened, for its own picture and the next program.
    fn light_up(&mut self) -> DeviceResult<()> {
        if self.dark {
            self.send_brightness(self.brightness.filter(|&b| b > 0).unwrap_or(VISIBLE))?;
        }
        Ok(())
    }

    fn show_own_picture(&mut self) -> DeviceResult<()> {
        self.forget_pictures();
        let generation = self.model.generation;
        let report = messages::own_picture(generation);
        let link = self.link()?;
        if generation == Generation::Original
            && let Some(at) = link.pictured
        {
            let since = link.clock.now().saturating_duration_since(at);
            link.clock.sleep(ORIGINAL_HAND_BACK.saturating_sub(since));
        }
        link.setting(&report)
    }

    /// The reports that draw key `index`, or what is beside the keys past the last.
    fn reports(&mut self, index: usize, piece: &Frame) -> DeviceResult<Vec<Vec<u8>>> {
        let on_key = index < self.model.keys();
        if on_key && self.model.generation == Generation::One {
            return Ok(messages::bmp_picture(index as u8, &messages::bmp(piece)));
        }
        if on_key && self.model.generation == Generation::Original {
            let wire = self.model.wire_key(index) as u8;
            return Ok(messages::original_picture(wire, &messages::original_bmp(piece)));
        }
        let turned = piece.rotated(self.model.turn.degrees());
        if on_key {
            return Ok(messages::key_picture(
                index as u8,
                &self.key_jpeg.encode(&turned)?,
            ));
        }
        match (self.model.extra, &mut self.extra_jpeg) {
            (Extra::Strip { named, .. }, Some(jpeg)) => {
                Ok(messages::strip_picture(named, &jpeg.encode(&turned)?))
            }
            (Extra::InfoBar { .. }, Some(jpeg)) => {
                Ok(messages::info_bar_picture(&jpeg.encode(&turned)?))
            }
            _ => Ok(Vec::new()),
        }
    }

    /// Draws what is at `area` of `frame` if it changed.
    fn update(&mut self, index: usize, frame: &Frame, area: Area) -> DeviceResult<()> {
        let piece = cut(frame, area);
        if self.shown[index].as_ref() == Some(&piece) {
            return Ok(());
        }
        self.shown[index] = None;
        let reports = self.reports(index, &piece)?;
        self.link()?.picture(&reports)?;
        self.shown[index] = Some(piece);
        Ok(())
    }
}

/// The part of `frame` at `area`, which lies inside it.
fn cut(frame: &Frame, area: Area) -> Frame {
    let row = frame.width() as usize * 4;
    let mut rgba = Vec::with_capacity((area.w * area.h * 4) as usize);
    for y in area.y..area.y + area.h {
        let at = y as usize * row + area.x as usize * 4;
        rgba.extend_from_slice(&frame.rgba()[at..at + area.w as usize * 4]);
    }
    Frame::from_rgba(area.w, area.h, rgba).expect("the rows of the area")
}

/// The average colour of `frame` at `area`.
fn average(frame: &Frame, area: Area) -> [u8; 3] {
    let piece = cut(frame, area);
    let count = area.w * area.h;
    std::array::from_fn(|c| {
        let sum: u32 = piece
            .rgba()
            .chunks_exact(4)
            .map(|px| u32::from(px[c]))
            .sum();
        ((sum + count / 2) / count) as u8
    })
}

impl LcdDevice for StreamDeck {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        LcdCapabilities {
            live: Some(LiveCaps {
                max_fps: MAX_FPS,
                default_fps: DEFAULT_FPS,
                format: match self.model.generation {
                    Generation::Original | Generation::One => FrameFormat::Raw,
                    Generation::Two => FrameFormat::Jpeg,
                },
            }),
            can_turn_off: true,
            has_device_mode: true,
            brightness: true,
            keepalive_ms: Some(KEEPALIVE_MS),
            notes: [
                "Experimental: not yet tested on real hardware.",
                "Off until you turn it on. Quit Elgato's Stream Deck app (or Companion, \
                 OpenDeck) first: only one program can draw on the keys.",
                "One picture across the whole screen, seen through the keys.",
                // What `keys.rs` hears.
                match self.model.extra {
                    Extra::Strip { .. } => "The keys and dials can be hotkeys on the Keybinds page; the touch strip can't.",
                    Extra::InfoBar { .. } => "The keys and the two touch points can be hotkeys on the Keybinds page.",
                    Extra::Nothing => "The keys can be hotkeys on the Keybinds page.",
                },
            ]
            .into_iter()
            .chain((self.model.generation == Generation::Original).then_some(ORIGINAL_NOTE))
            .map(String::from)
            .collect(),
            ..Default::default()
        }
    }

    /// Opens the deck, or opens it afresh (after the PC slept).
    fn start(&mut self) -> DeviceResult<()> {
        self.link = None;
        self.mode = None;
        self.sent_brightness = None;
        self.forget_pictures();
        let mut link = Link {
            io: (self.opener)()?,
            gate: Gate::new(self.model),
            clock: Arc::clone(&self.clock),
            pictured: None,
        };
        let generation = self.model.generation;
        let name = &self.info.name;
        if self.info.serial.is_none() {
            self.info.serial = told(name, "serial number", link.serial(generation))?;
        }
        if self.info.firmware.is_none() {
            self.info.firmware = told(name, "firmware version", link.firmware(generation))?;
        }
        self.link = Some(link);
        Ok(())
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        self.link()?;
        if self.mode != Some(LcdMode::Live) {
            self.set_mode(&LcdMode::Live)?;
        }
        let (w, h) = self.model.panel;
        let frame = &frame.resized(w, h, Fit::Cover);
        let keys = self.model.keys();
        for key in 0..keys {
            self.update(key, frame, self.model.key_area(key))?;
        }
        match self.model.extra {
            Extra::Nothing => {}
            Extra::Strip { area, .. } => self.update(keys, frame, area)?,
            Extra::InfoBar { area, points } => {
                self.update(keys, frame, area)?;
                for (i, point) in points.into_iter().enumerate() {
                    let colour = average(frame, point);
                    if self.points_shown[i] != Some(colour) {
                        self.points_shown[i] = None;
                        self.link()?
                            .setting(&messages::point_colour(i as u8, colour))?;
                        self.points_shown[i] = Some(colour);
                    }
                }
            }
        }
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        let percent = percent.min(100);
        self.brightness = Some(percent);
        // A screen turned off stays dark: it gets the new value when it lights up.
        if self.link.is_none() || self.mode == Some(LcdMode::Off) {
            return Ok(());
        }
        self.send_brightness(percent)
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        match mode {
            LcdMode::Live => {
                self.link()?;
                if self.dark {
                    self.send_brightness(self.brightness.unwrap_or(VISIBLE))?;
                }
                self.forget_pictures();
            }
            LcdMode::Device => {
                self.light_up()?;
                self.show_own_picture()?;
            }
            LcdMode::Off => self.send_brightness(0)?,
            other => return Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        }
        self.mode = Some(mode.clone());
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    /// The deck needs no keepalive: this only looks whether it is still there.
    fn keepalive(&mut self) -> DeviceResult<()> {
        match &mut self.link {
            Some(link) => link.drain(),
            None => Ok(()),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        if self.link.is_none() {
            return Ok(());
        }
        let lit = self.light_up();
        let handed_back = self.show_own_picture();
        self.link = None;
        self.mode = None;
        lit.and(handed_back)
    }
}

/// Lists one deck. Nothing is opened or sent before [`LcdDevice::start`].
pub fn open(
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let model = models::model(entry.pid)
        .ok_or_else(|| DeviceError::Unsupported(format!("Stream Deck {:04x}", entry.pid)))?;
    let id = stable_id(DRIVER, info);
    let lcd = LcdInfo {
        id: id.clone(),
        name: entry.name.into(),
        vendor: entry.vendor.into(),
        driver: DRIVER.into(),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        firmware: None,
        width: model.panel.0,
        height: model.panel.1,
        shape: LcdShape::Rectangle,
    };
    // Looked for by its ids each time: its old path may be another device's by then.
    let opener = move || {
        let api =
            candela_drivers::hid_util::search::list_all().map_err(|e| DeviceError::Io(format!("USB HID unavailable: {e}")))?;
        let deck = api
            .device_list()
            .find(|d| entry.matches_hid(d) && stable_id(DRIVER, d) == id)
            .ok_or(DeviceError::Disconnected)?;
        hid_util::open_device(&api, deck)
            .map(|h| Box::new(h) as Box<dyn HidIo>)
            .map_err(|e| open_error(e, HOLDERS))
    };
    Ok(Box::new(StreamDeck::new(
        lcd,
        model,
        Box::new(opener),
        Arc::new(SystemClock),
    )))
}
