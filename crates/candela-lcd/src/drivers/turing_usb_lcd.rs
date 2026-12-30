//! Turing (TURZX) screens that are a USB device of their own, vendor id `1CBE`:
//! 2.1" to 14.5", 400×400 to 2560×720. The older ones on a serial port are
//! [`super::turing`]'s. Live pictures and brightness only: nothing is stored in the
//! screen, and its files, settings and own rotation are never touched.
//!
//! **Experimental**, untested on real hardware. Written from
//! `docs/protocols/turing-usb.md`.
//!
//! Protocol, on interface 0 (bulk OUT `01`, IN `81`): every command is one transfer of
//! an encrypted 512-byte header and, for a picture, the picture right behind it. The
//! header is the one Lian Li's screens on the same vendor id take, so it comes from
//! [`super::lianli_crypto`]. (Its time counts from when the screen was opened, not from
//! midnight; the screens don't check it.) Every command has one reply, which repeats
//! its number; replies to earlier commands are skipped.
//!
//! - **Open**: only an interface that looks as described, and then only a screen that
//!   answers the hello, for the vendor id is shared with other makers' devices.
//! - **Start**: the screen's own clip and any stream are stopped, a transparent PNG
//!   clears the layer above the pictures, then comes the brightness.
//! - **Pictures**: baseline JPEGs of at most 950,000 bytes, the next one only after the
//!   reply to the last. The picture stays, so a still one isn't repeated.
//! - A command cut short or without a reply ends the connection, which is opened
//!   afresh: these screens may hang after a picture that was cut off.
//!
//! The screen's own start clip comes back when it loses its power; the commands that
//! would bring it back earlier are among those Candela must never send (section 11).
//! [`Model::check`] reads every message back before it goes out and lets only the seven
//! commands of section 6 through.
//!
//! Left out: Lian Li's screens on this vendor id ([`super::lianli_usb_lcd`]), those that
//! may have a pump behind the same interface, and the sizes whose width is no multiple
//! of 16 (`0068`, `0113`, `0392`), which the screen's JPEG decoder may skew.

use super::SupportedLcd;
use super::lianli_crypto::{
    CMD_BRIGHTNESS, CMD_GET_VER, CMD_PUSH_JPG, CMD_PUSH_PNG, CMD_STOP_PLAY, HEADER_LEN,
    PacketBuilder, decrypt_header,
};
use super::thermalright_screens::{Painter, Panel, Pixels};
use crate::clock::{Clock, SystemClock};
use crate::device::{
    FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
use crate::encode::{JpegEncoder, JpegSettings, Subsampling, encode_png_rgba};
use crate::frame::Frame;
use crate::transport::usb::{InterfaceShape, NusbBulk};
use crate::transport::{BulkIo, stable_tail};
use candela_core::{DeviceError, DeviceOption, DeviceResult};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "turing_usb_lcd";

const VID: u16 = 0x1CBE;
const HOLDERS: &str =
    "TURZX, Libre Panel or turing-smart-screen-python may hold the screen; quit it and retry";

const fn entry(pid: u16, name: &'static str) -> SupportedLcd {
    SupportedLcd {
        driver: DRIVER,
        vendor: "Turing",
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
    entry(0x0028, "Turing 2.8″ round USB screen"),
    entry(0x0046, "Turing 4.6″ USB screen"),
    entry(0x0050, "Turing 5.2″ USB screen"),
    entry(0x0080, "Turing 8″ USB screen"),
    entry(0x0088, "Turing 8.8″ USB screen"),
    entry(0x0092, "Turing 9.2″ USB screen"),
    entry(0x0123, "Turing 12.3″ USB screen"),
    entry(0x0021, "Turing 2.1″ round USB screen"),
    entry(0x0034, "Turing 3.4″ round USB screen"),
    entry(0x0288, "Turing 2.88″ round USB screen"),
    entry(0x0035, "Turing 3.5″ USB screen"),
    entry(0x0016, "Turing 400×400 USB screen"),
    entry(0x0040, "Turing 4″ USB screen"),
    entry(0x0045, "Turing 4.5″ USB screen"),
    entry(0x0055, "Turing 5″ USB screen"),
    entry(0x0070, "Turing 7″ USB screen"),
    entry(0x0109, "Turing 10″ USB screen"),
    entry(0x0124, "Turing 12.4″ USB screen"),
    entry(0x0126, "Turing 12.68″ USB screen"),
    entry(0x0145, "Turing 14.5″ USB screen"),
];

const EP_OUT: u8 = 0x01;
const EP_IN: u8 = 0x81;
const PACKET: usize = 512;

/// The two commands Lian Li's screens don't have; the others are in
/// [`super::lianli_crypto`].
const CMD_STOP_CLIP: u8 = 0x6F;
const CMD_CLIP_STATE: u8 = 0x70;
/// In a reply: accepted.
const ACCEPTED: u8 = 0xC8;

const MAX_PICTURE: usize = 950_000;
const JPEG_QUALITY: u8 = 95;
const MAX_FPS: f32 = 30.0;
const DEFAULT_FPS: f32 = 10.0;

/// Long, so that a slow moment never cuts a picture short.
const WRITE_WAIT: Duration = Duration::from_secs(10);
const REPLY_WAIT: Duration = Duration::from_secs(5);
const HELLO_WAIT: Duration = Duration::from_secs(2);
const HELLO_PAUSE: Duration = Duration::from_millis(100);
const HELLO_TRIES: u32 = 10;
/// A screen that says nothing at all is given up after this long, before the tries are
/// used up: only the first third of a second after power-on is lost.
const HELLO_MAX: Duration = Duration::from_secs(6);
const CLIP_POLL: Duration = Duration::from_millis(100);
const CLIP_POLLS: u32 = 10;
/// The 12.3" may not answer the PNG.
const PNG_WAIT: Duration = Duration::from_millis(100);
/// Replies to earlier commands read past, at most.
const MAX_LATE: usize = 20;
const DRAIN_WAIT: Duration = Duration::from_millis(5);
/// Room for a reply and the empty packet that ends it.
const REPLY_ROOM: usize = 1024;

/// One screen's size and habits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    /// The size of the pictures it takes.
    pub width: u32,
    pub height: u32,
    pub shape: LcdShape,
    /// Columns at the right edge of the picture that are left black.
    pub hidden: u32,
    /// The 12.3": brightness stops at 80, and the PNG may stay without a reply.
    pub dimmed: bool,
}

/// The model of a product id (section 2).
pub fn model_for(pid: u16) -> Option<Model> {
    let (width, height) = match pid {
        0x0021 | 0x0028 | 0x0034 | 0x0288 => (480, 480),
        0x0016 => (400, 400),
        0x0035 => (640, 480),
        0x0040 => (720, 720),
        0x0045 => (1024, 768),
        0x0046 => (320, 960),
        0x0050 | 0x0055 => (720, 1280),
        0x0070 | 0x0080 => (800, 1280),
        0x0088 => (480, 1920),
        0x0092 => (464, 1920),
        0x0109 => (1200, 1920),
        0x0123 => (720, 1920),
        0x0124 => (2560, 666),
        0x0126 => (1920, 140),
        0x0145 => (2560, 720),
        _ => return None,
    };
    let round = matches!(pid, 0x0021 | 0x0028 | 0x0034 | 0x0288);
    Some(Model {
        width,
        height,
        shape: if round {
            LcdShape::Round
        } else {
            LcdShape::Rectangle
        },
        // The glass shows 462 columns, the decoder needs 464.
        hidden: if pid == 0x0092 { 2 } else { 0 },
        dimmed: pid == 0x0123,
    })
}

impl Model {
    fn brightness(&self, percent: u8) -> u8 {
        let p = percent.min(100);
        if self.dimmed {
            (u16::from(p) * 4 / 5) as u8
        } else {
            p
        }
    }

    fn panel(&self) -> Panel {
        let pixels = Pixels::Jpeg { limit: MAX_PICTURE };
        Panel::new("", (self.width, self.height), pixels, 0)
    }

    /// The PNG that empties the layer above the pictures: fully transparent, with an
    /// alpha channel, as big as the picture.
    fn clear_layer(&self) -> Vec<u8> {
        let rgba = vec![0; self.width as usize * self.height as usize * 4];
        let frame = Frame::from_rgba(self.width, self.height, rgba).expect("size matches");
        encode_png_rgba(&frame, 6)
    }

    /// The allow-list. It decrypts the header again and compares all of it: one of the
    /// seven commands, its argument in range, zeros in the rest, and behind it exactly
    /// the announced bytes, a JPEG for this screen or the transparent PNG.
    pub fn check(&self, message: &[u8]) -> Result<(), String> {
        let (header, payload) = message
            .split_at_checked(HEADER_LEN)
            .ok_or("shorter than a header")?;
        let plain = decrypt_header(header).ok_or("not a header")?;
        let command = plain[0];
        if plain[1..4] != [0, 0x1A, 0x6D] {
            return Err("other fixed bytes".into());
        }
        let args = &plain[8..];
        let used = match command {
            CMD_GET_VER | CMD_STOP_CLIP | CMD_CLIP_STATE | CMD_STOP_PLAY => 0,
            CMD_BRIGHTNESS => 1,
            CMD_PUSH_JPG | CMD_PUSH_PNG => 4,
            _ => return Err(format!("command {command} isn't one Candela sends")),
        };
        if args[used..].iter().any(|&b| b != 0) {
            return Err(format!("command {command} with more arguments than it has"));
        }
        if used == 4 {
            let len = u32::from_be_bytes([args[0], args[1], args[2], args[3]]);
            if len as usize != payload.len() {
                return Err(format!("{} bytes behind a header for {len}", payload.len()));
            }
            return if command == CMD_PUSH_JPG {
                self.panel().check_payload(payload)
            } else if payload == self.clear_layer() {
                Ok(())
            } else {
                Err("a PNG other than the transparent one".into())
            };
        }
        if used == 1 && args[0] > self.brightness(100) {
            return Err(format!("brightness {}", args[0]));
        }
        if !payload.is_empty() {
            return Err(format!("command {command} with a payload"));
        }
        Ok(())
    }
}

/// Whether an interface looks as section 2 describes it. Nothing is sent for this.
fn looks_right(shape: &InterfaceShape) -> bool {
    let has = |endpoint| shape.bulk.contains(&(endpoint, PACKET));
    shape.class == 0xFF && has(EP_OUT) && has(EP_IN)
}

/// USB ports whose screen stayed silent: one try is enough the next time.
static SILENT: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn was_silent(port: &str) -> bool {
    let list = SILENT.lock().unwrap_or_else(|e| e.into_inner());
    list.iter().any(|p| p == port)
}

fn note_silent(port: &str, silent: bool) {
    let mut list = SILENT.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|p| p != port);
    if silent {
        list.push(port.to_string());
    }
}

/// An open Turing USB screen.
pub struct TuringUsbLcd {
    info: LcdInfo,
    model: Model,
    bulk: Box<dyn BulkIo>,
    clock: Arc<dyn Clock>,
    builder: PacketBuilder,
    painter: Painter,
    jpeg: JpegEncoder,
    /// The hello was answered since the last stop or sleep.
    greeted: bool,
    started: bool,
    brightness: u8,
    mode: Option<LcdMode>,
    /// The last frame shown, not yet turned.
    last: Option<Frame>,
    sent_at: Option<Instant>,
}

impl TuringUsbLcd {
    /// Builds a driver over any transport (tests use [`crate::transport::mock`]).
    /// `info`'s size is set to the model's.
    pub fn new(info: LcdInfo, model: Model, bulk: Box<dyn BulkIo>, clock: Arc<dyn Clock>) -> Self {
        // What is drawn; the hidden columns are added after turning it.
        let mut drawn = model.panel();
        drawn.width -= model.hidden;
        let mut s = Self {
            info,
            model,
            bulk,
            builder: PacketBuilder::new(clock.clone()),
            clock,
            painter: Painter::new(drawn),
            jpeg: JpegEncoder::new(JpegSettings {
                quality: JPEG_QUALITY,
                subsampling: Subsampling::S420,
                jfif_component_ids: true,
                max_bytes: Some(MAX_PICTURE),
            }),
            greeted: false,
            started: false,
            brightness: 100,
            mode: None,
            last: None,
            sent_at: None,
        };
        s.take_size();
        s
    }

    fn take_size(&mut self) {
        (self.info.width, self.info.height) = self.painter.size();
    }

    /// The only way anything reaches the screen: what [`Model::check`] lets through, in
    /// one transfer. One that is cut short ends the connection.
    fn send(&mut self, message: &[u8]) -> DeviceResult<()> {
        self.model
            .check(message)
            .map_err(|why| DeviceError::Protocol(format!("refusing to send: {why}")))?;
        let why = match self.bulk.write(EP_OUT, message, WRITE_WAIT) {
            Ok(n) if n == message.len() => return Ok(()),
            Ok(n) => format!("{n} of {} bytes", message.len()),
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(e) => e.to_string(),
        };
        tracing::warn!("{}: a message was cut off ({why})", self.info.name);
        Err(DeviceError::Disconnected)
    }

    /// The reply to `command`, past those to earlier commands; `None` when it doesn't
    /// come within `wait`.
    fn reply(&mut self, command: u8, wait: Duration) -> DeviceResult<Option<Vec<u8>>> {
        let deadline = self.clock.now() + wait;
        let mut buf = [0; REPLY_ROOM];
        for _ in 0..=MAX_LATE {
            let left = deadline.saturating_duration_since(self.clock.now());
            if left.is_zero() {
                break;
            }
            match self.bulk.read(EP_IN, &mut buf, left) {
                Ok(n) if n > 8 && buf[0] == command => return Ok(Some(buf[..n].to_vec())),
                Ok(_) => {}
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    /// Sends a command with `payload` behind it and waits for its reply. Without one the
    /// connection ends.
    fn ask(&mut self, command: u8, args: &[u8], payload: &[u8]) -> DeviceResult<Vec<u8>> {
        let mut message = self.builder.header(command, args);
        message.extend_from_slice(payload);
        self.send(&message)?;
        self.reply(command, REPLY_WAIT)?.ok_or_else(|| {
            tracing::warn!("{}: no reply to command {command}", self.info.name);
            DeviceError::Disconnected
        })
    }

    /// Says hello until the screen answers with its firmware's name.
    pub fn greet(&mut self) -> DeviceResult<()> {
        let mut buf = [0; REPLY_ROOM];
        for _ in 0..MAX_LATE {
            if self.bulk.read(EP_IN, &mut buf, DRAIN_WAIT).is_err() {
                break;
            }
        }
        let silent_before = was_silent(&self.info.location);
        let began = self.clock.now();
        for n in 0..if silent_before { 1 } else { HELLO_TRIES } {
            if n > 0 {
                self.clock.sleep(HELLO_PAUSE);
            }
            let hello = self.builder.get_ver();
            self.send(&hello)?;
            // Just after power-on it may send the hello itself back.
            let r = match self.bulk.read(EP_IN, &mut buf, HELLO_WAIT) {
                Ok(n) => &buf[..n],
                Err(DeviceError::Timeout) => &[],
                Err(e) => return Err(e),
            };
            if r.starts_with(&[CMD_GET_VER, ACCEPTED]) && r.len() > 8 {
                let text = r[8..].split(|&b| b == 0).next().unwrap_or_default();
                let firmware = String::from_utf8_lossy(text).trim().to_string();
                tracing::info!("{}: firmware {firmware}", self.info.name);
                self.info.firmware = Some(firmware).filter(|f| !f.is_empty());
                self.greeted = true;
                note_silent(&self.info.location, false);
                return Ok(());
            }
            if self.clock.now().saturating_duration_since(began) >= HELLO_MAX {
                break;
            }
        }
        note_silent(&self.info.location, true);
        Err(DeviceError::Io(
            "the screen doesn't answer; if it stays that way, unplug it and plug it in again"
                .into(),
        ))
    }

    /// The JPEG message that shows `frame`.
    fn picture(&mut self, frame: &Frame) -> DeviceResult<Vec<u8>> {
        let mut turned = self.painter.turned(frame);
        if self.model.hidden > 0 {
            turned = with_black_columns(&turned, self.model.hidden);
        }
        self.jpeg.encode(&turned)
    }

    fn show(&mut self, frame: &Frame) -> DeviceResult<()> {
        if let Some(t) = self.sent_at {
            let gap = Duration::from_secs_f32(1.0 / MAX_FPS);
            let wait = gap.saturating_sub(self.clock.now().saturating_duration_since(t));
            if !wait.is_zero() {
                self.clock.sleep(wait);
            }
        }
        let jpeg = self.picture(frame)?;
        self.sent_at = Some(self.clock.now());
        let r = self.ask(CMD_PUSH_JPG, &(jpeg.len() as u32).to_be_bytes(), &jpeg)?;
        if r[1] != ACCEPTED && r[8] != ACCEPTED {
            return Err(DeviceError::Protocol(format!(
                "the screen didn't take a picture: {:02x?}",
                &r[..9]
            )));
        }
        Ok(())
    }
}

/// `frame` with `columns` of black at its right edge.
fn with_black_columns(frame: &Frame, columns: u32) -> Frame {
    let mut rgba = Vec::new();
    for row in frame.rgba().chunks_exact(frame.width() as usize * 4) {
        rgba.extend_from_slice(row);
        for _ in 0..columns {
            rgba.extend([0, 0, 0, 255]);
        }
    }
    Frame::from_rgba(frame.width() + columns, frame.height(), rgba).expect("size matches")
}

impl LcdDevice for TuringUsbLcd {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        LcdCapabilities {
            live: Some(LiveCaps {
                max_fps: MAX_FPS,
                default_fps: DEFAULT_FPS,
                format: FrameFormat::Jpeg,
            }),
            can_turn_off: true,
            brightness: true,
            notes: vec![
                "Experimental: not yet tested on real hardware.".into(),
                "The last picture stays when Candela stops; the screen's own clip returns when \
                 it loses power."
                    .into(),
                "Quit the maker's app (TURZX) first: it holds the screen.".into(),
            ],
            ..Default::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        if !self.greeted {
            self.greet().map_err(|e| {
                tracing::warn!("{}: {e}", self.info.name);
                DeviceError::Disconnected
            })?;
        }
        // The next start, such as after sleep, says hello again.
        self.greeted = false;
        self.started = false;
        self.ask(CMD_STOP_CLIP, &[], &[])?;
        for n in 0..CLIP_POLLS {
            if n > 0 {
                self.clock.sleep(CLIP_POLL);
            }
            if self.ask(CMD_CLIP_STATE, &[], &[])?[8] == 0 {
                break;
            }
        }
        self.ask(CMD_STOP_PLAY, &[], &[])?;
        let png = self.model.clear_layer();
        let len = (png.len() as u32).to_be_bytes();
        if self.model.dimmed {
            let mut message = self.builder.header(CMD_PUSH_PNG, &len);
            message.extend_from_slice(&png);
            self.send(&message)?;
            // A reply that comes later is read past by the next command.
            self.reply(CMD_PUSH_PNG, PNG_WAIT)?;
        } else {
            self.ask(CMD_PUSH_PNG, &len, &png)?;
        }
        self.started = true;
        self.set_brightness(self.brightness)
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        if !self.started {
            return Err(DeviceError::Protocol("not started".into()));
        }
        self.show(frame)?;
        self.last = Some(frame.clone());
        self.mode = Some(LcdMode::Live);
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        self.brightness = percent.min(100);
        if self.started {
            let level = self.model.brightness(self.brightness);
            self.ask(CMD_BRIGHTNESS, &[level], &[])?;
        }
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        match mode {
            LcdMode::Live => {}
            LcdMode::Off => {
                self.last = None;
                if self.started {
                    let (w, h) = self.painter.size();
                    self.show(&Frame::solid(w, h, [0, 0, 0]))?;
                }
            }
            other => return Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        }
        self.mode = Some(mode.clone());
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn options(&self) -> Vec<DeviceOption> {
        self.painter.options()
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if !self.painter.set_option(key, value)? {
            return Ok(());
        }
        let before = (self.info.width, self.info.height);
        self.take_size();
        let Some(frame) = self.last.take() else {
            return Ok(());
        };
        // On its side now: the next frame comes in the new size.
        if self.started && before == (self.info.width, self.info.height) {
            return self.show_frame(&frame);
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // The last picture stays.
        self.started = false;
        self.last = None;
        Ok(())
    }
}

/// Opens a matched screen: checks that its interface is the described one, which
/// sends nothing, and then waits for the answer to a hello.
pub fn open(
    dev: nusb::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let model = model_for(entry.pid)
        .ok_or_else(|| DeviceError::Unsupported(format!("product {:04x}", entry.pid)))?;
    let serial = dev.serial_number().map(str::to_string);
    let location = crate::transport::usb::location(&dev);
    let bulk = NusbBulk::open(dev, 0, false, &[], HOLDERS)?;
    let shape = bulk.shape()?;
    if !looks_right(&shape) {
        return Err(DeviceError::Unsupported(format!(
            "not a screen Candela knows, though it has the USB ids of one ({shape:02x?})"
        )));
    }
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
        firmware: None,
        width: 0,
        height: 0,
        shape: model.shape,
    };
    let mut lcd = TuringUsbLcd::new(info, model, Box::new(bulk), Arc::new(SystemClock));
    lcd.greet()?;
    Ok(Box::new(lcd))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode::jpeg_info;
    use crate::transport::mock::{Event, Fail, MockBus, Reply};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The commands of a session, by number.
    const START: [u8; 5] = [0x6F, 0x70, 0x7B, 0x66, 0x0E];

    fn plain(message: &[u8]) -> Vec<u8> {
        decrypt_header(&message[..512]).unwrap()
    }

    fn reply(command: u8) -> Vec<u8> {
        let mut r = vec![0; 512];
        (r[0], r[1]) = (command, ACCEPTED);
        if command == CMD_GET_VER {
            r[8..23].copy_from_slice(b"turzx_0001_0015");
        }
        r
    }

    /// A screen that answers every command.
    fn answering(bus: &MockBus) {
        bus.respond(|e| match e {
            Event::BulkWrite { data, .. } => vec![Reply::Bulk(reply(plain(data)[0]))],
            _ => vec![],
        });
    }

    fn screen(bus: &MockBus, pid: u16) -> TuringUsbLcd {
        // A port of its own for every test: silent ones are remembered.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let info = LcdInfo {
            id: "test".into(),
            name: "test".into(),
            vendor: "Turing".into(),
            driver: DRIVER.into(),
            location: format!("mock {}", NEXT.fetch_add(1, Ordering::Relaxed)),
            serial: None,
            firmware: None,
            width: 0,
            height: 0,
            shape: LcdShape::Rectangle,
        };
        let model = model_for(pid).unwrap();
        TuringUsbLcd::new(info, model, Box::new(bus.bulk()), bus.clock())
    }

    fn started(bus: &MockBus, pid: u16) -> TuringUsbLcd {
        answering(bus);
        let mut d = screen(bus, pid);
        d.greet().unwrap();
        d.start().unwrap();
        bus.clear_events();
        d
    }

    fn commands(bus: &MockBus) -> Vec<u8> {
        let writes = bus.bulk_writes();
        writes.iter().map(|(_, m)| plain(m)[0]).collect()
    }

    /// A plain header as section 13 writes it, in the envelope of section 4.
    fn wrapped(command: u8, args: &[u8]) -> Vec<u8> {
        PacketBuilder::new(MockBus::new().clock()).header(command, args)
    }

    #[test]
    fn every_entry_has_its_model_and_no_other_makers_screen_is_among_them() {
        for e in SUPPORTED {
            let m = model_for(e.pid).unwrap_or_else(|| panic!("{}", e.name));
            assert_eq!(m.width % 16, 0, "{}", e.name);
            assert!(e.usb_bulk && e.experimental && e.vid == 0x1CBE);
            assert_eq!(m.shape == LcdShape::Round, e.name.contains("round"));
        }
        for pid in [
            0x0005, 0x0006, 0xA018, 0xA019, 0xA021, 0xA034, 0xA065, 0xA068, 0xA088, 0xA092, 0xB021,
            0xB034, 0xA062, 0xB062, 0xC062, 0xB065, 0x0113, 0x0068, 0x0392, 0xAD11,
        ] {
            assert_eq!(model_for(pid), None, "{pid:04x}");
            assert!(SUPPORTED.iter().all(|e| e.pid != pid));
        }
        let size = |pid| model_for(pid).map(|m| (m.width, m.height)).unwrap();
        assert_eq!(size(0x0028), (480, 480));
        assert_eq!(size(0x0046), (320, 960));
        assert_eq!(size(0x0050), (720, 1280));
        assert_eq!(size(0x0080), (800, 1280));
        assert_eq!(size(0x0088), (480, 1920));
        assert_eq!(size(0x0092), (464, 1920));
        assert_eq!(size(0x0123), (720, 1920));
    }

    #[test]
    fn only_the_described_interface_is_spoken_to() {
        let shape = |class, bulk: &[(u8, usize)]| InterfaceShape {
            number: 0,
            class,
            bulk: bulk.to_vec(),
        };
        assert!(looks_right(&shape(0xFF, &[(0x01, 512), (0x81, 512)])));
        for other in [
            shape(0x08, &[(0x01, 512), (0x81, 512)]),
            shape(0xFF, &[(0x01, 64), (0x81, 64)]),
            shape(0xFF, &[(0x02, 512), (0x81, 512)]),
            shape(0xFF, &[(0x01, 512)]),
            shape(0xFF, &[]),
        ] {
            assert!(!looks_right(&other), "{other:?}");
        }
    }

    #[test]
    fn messages_match_the_golden_packets() {
        let golden = |message: &[u8], head: &[u8]| {
            let p = plain(message);
            assert_eq!(p.len(), 500);
            assert_eq!(p[..head.len()], *head);
            assert!(p[head.len()..].iter().all(|&b| b == 0));
            assert_eq!(message[504..512], [0, 0, 0, 0, 0, 0, 0xA1, 0x1A]);
        };
        // The first header of a builder, with no time passed, says 1 ms.
        let fresh = |pid| {
            let bus = MockBus::new();
            answering(&bus);
            let d = screen(&bus, pid);
            (bus, d)
        };
        // 1: hello.
        let (bus, mut d) = fresh(0x0088);
        d.greet().unwrap();
        let sent = bus.bulk_writes();
        assert_eq!((sent.len(), sent[0].0, sent[0].1.len()), (1, 1, 512));
        // Emptying the pipe took 5 ms.
        golden(&sent[0].1, &[0x0A, 0, 0x1A, 0x6D, 5, 0, 0, 0]);
        let first = wrapped(CMD_GET_VER, &[]);
        golden(&first, &[0x0A, 0, 0x1A, 0x6D, 1, 0, 0, 0]);
        assert_eq!(d.info().firmware.as_deref(), Some("turzx_0001_0015"));
        // 2 and 3: brightness 60, and 100 % on the 12.3".
        for (pid, percent, level) in [(0x0088, 60, 0x3C), (0x0123, 100, 0x50)] {
            let (bus, mut d) = fresh(pid);
            d.started = true;
            d.set_brightness(percent).unwrap();
            let sent = bus.bulk_writes();
            golden(&sent[0].1, &[0x0E, 0, 0x1A, 0x6D, 1, 0, 0, 0, level]);
        }
        // 4 and 5: lengths, high byte first.
        let png = wrapped(CMD_PUSH_PNG, &1024u32.to_be_bytes());
        golden(&png, &[0x66, 0, 0x1A, 0x6D, 1, 0, 0, 0, 0, 0, 4, 0]);
        let jpg = wrapped(CMD_PUSH_JPG, &200_000u32.to_be_bytes());
        golden(&jpg, &[0x65, 0, 0x1A, 0x6D, 1, 0, 0, 0, 0, 3, 0x0D, 0x40]);
        // 6 and 7.
        for command in [0x6F, 0x70, 0x7B] {
            let (bus, mut d) = fresh(0x0088);
            d.ask(command, &[], &[]).unwrap();
            let sent = bus.bulk_writes();
            golden(&sent[0].1, &[command, 0, 0x1A, 0x6D, 1, 0, 0, 0]);
        }
    }

    #[test]
    fn a_start_stops_the_clip_clears_the_layer_and_sets_the_brightness() {
        let bus = MockBus::new();
        // A reply a crashed program left behind.
        bus.push_bulk(reply(0x65));
        answering(&bus);
        let mut d = screen(&bus, 0x0088);
        d.set_brightness(40).unwrap();
        d.greet().unwrap();
        assert_eq!(commands(&bus), [0x0A]);
        assert!(d.show_frame(&Frame::solid(480, 1920, [0; 3])).is_err());
        d.start().unwrap();
        assert_eq!(commands(&bus)[1..], START);
        let sent = bus.bulk_writes();
        assert_eq!(sent[4].1[512..], d.model.clear_layer());
        // Colour type 6: with alpha.
        assert_eq!(sent[4].1[512 + 24..][..2], [8, 6]);
        assert_eq!(plain(&sent[5].1)[8], 40);
        // Started again, such as after sleep: all of it, from the hello.
        bus.clear_events();
        d.start().unwrap();
        assert_eq!(commands(&bus)[..1], [0x0A]);
        assert_eq!(commands(&bus)[1..], START);
        // Reads have room for the empty packet, and the reply is always taken.
        assert_eq!(bus.bulk_writes().len(), 6);
        // A clip that goes on is asked about ten times.
        bus.clear_events();
        bus.respond(|e| match e {
            Event::BulkWrite { data, .. } => {
                let command = plain(data)[0];
                let mut r = reply(command);
                if command == CMD_CLIP_STATE {
                    r[8] = 1;
                }
                vec![Reply::Bulk(r)]
            }
            _ => vec![],
        });
        d.start().unwrap();
        let polls = commands(&bus).iter().filter(|c| **c == 0x70).count();
        assert_eq!((polls, bus.sleeps()), (10, vec![CLIP_POLL; 9]));
    }

    #[test]
    fn the_hello_is_repeated_until_it_is_answered() {
        // Just after power-on: an echo, silence, then the answer.
        let bus = MockBus::new();
        let mut n = 0;
        bus.respond(move |e| {
            let Event::BulkWrite { data, .. } = e else {
                return vec![];
            };
            n += 1;
            match n {
                1 => vec![Reply::Bulk(data.clone())],
                2 => vec![],
                _ => vec![Reply::Bulk(reply(0x0A))],
            }
        });
        screen(&bus, 0x0092).greet().unwrap();
        assert_eq!(commands(&bus), [0x0A; 3]);
        assert_eq!(bus.sleeps(), [HELLO_PAUSE; 2]);
        // Only echoes: ten tries. Nothing at all: given up sooner, and asked once the
        // next time.
        let bus = MockBus::new();
        bus.respond(|e| match e {
            Event::BulkWrite { data, .. } => vec![Reply::Bulk(data.clone())],
            _ => vec![],
        });
        assert!(screen(&bus, 0x0092).greet().is_err());
        assert_eq!(commands(&bus), [0x0A; 10]);
        let bus = MockBus::new();
        let mut d = screen(&bus, 0x0092);
        assert!(d.greet().is_err());
        assert_eq!(commands(&bus), [0x0A; 3]);
        bus.clear_events();
        assert!(d.greet().is_err());
        assert_eq!(commands(&bus), [0x0A]);
        assert!(matches!(d.start(), Err(DeviceError::Disconnected)));
        answering(&bus);
        d.greet().unwrap();
        assert!(!was_silent(&d.info.location));
    }

    #[test]
    fn pictures_are_one_transfer_and_wait_for_their_own_reply() {
        let bus = MockBus::new();
        let mut d = started(&bus, 0x0088);
        // Late replies to other commands are read past.
        bus.push_bulk(reply(0x7B));
        bus.push_bulk(reply(0x0E));
        let frame = Frame::solid(480, 1920, [10, 200, 30]);
        d.show_frame(&frame).unwrap();
        let sent = bus.bulk_writes();
        assert_eq!(sent.len(), 1);
        let (head, jpeg) = sent[0].1.split_at(512);
        assert_eq!(plain(head)[8..12], (jpeg.len() as u32).to_be_bytes());
        let info = jpeg_info(jpeg).unwrap();
        assert_eq!((info.width, info.height), (480, 1920));
        assert!(info.baseline);
        // Nothing for a still picture.
        bus.clear_events();
        bus.clock().sleep(Duration::from_secs(60));
        d.keepalive().unwrap();
        assert!(bus.bulk_writes().is_empty());
        // Paced to thirty a second.
        let t = bus.elapsed();
        for _ in 0..4 {
            d.show_frame(&frame).unwrap();
        }
        assert!(bus.elapsed() - t >= Duration::from_millis(99));
        // Not accepted: an error, but the connection stays.
        bus.respond(|_| vec![Reply::Bulk([&[0x65, 0][..], &[0; 510]].concat())]);
        assert!(matches!(
            d.show_frame(&frame),
            Err(DeviceError::Protocol(_))
        ));
    }

    #[test]
    fn a_message_cut_short_or_unanswered_ends_the_connection() {
        for fail in [Fail::Timeout, Fail::Stall, Fail::Short(700)] {
            let bus = MockBus::new();
            let mut d = started(&bus, 0x0088);
            bus.fail_bulk_writes(1, fail);
            let r = d.show_frame(&Frame::solid(480, 1920, [9; 3]));
            assert!(matches!(r, Err(DeviceError::Disconnected)), "{fail:?}");
            assert_eq!(bus.bulk_writes().len(), 1, "not sent again by itself");
        }
        let bus = MockBus::new();
        let mut d = started(&bus, 0x0088);
        bus.respond(|_| vec![]);
        let r = d.show_frame(&Frame::solid(480, 1920, [9; 3]));
        assert!(matches!(r, Err(DeviceError::Disconnected)));
        // Twenty replies to other commands are read past, not more.
        let bus = MockBus::new();
        let mut d = started(&bus, 0x0088);
        for _ in 0..21 {
            bus.push_bulk(reply(0x7B));
        }
        assert!(matches!(
            d.set_brightness(5),
            Err(DeviceError::Disconnected)
        ));
    }

    #[test]
    fn the_9_2_inch_screen_hides_its_last_two_columns() {
        let bus = MockBus::new();
        let mut d = started(&bus, 0x0092);
        assert_eq!((d.info().width, d.info().height), (462, 1920));
        d.show_frame(&Frame::solid(462, 1920, [255; 3])).unwrap();
        let sent = bus.bulk_writes();
        let info = jpeg_info(&sent[0].1[512..]).unwrap();
        assert_eq!((info.width, info.height), (464, 1920));
        let padded = with_black_columns(&Frame::solid(3, 2, [255; 3]), 2);
        assert_eq!(padded.width(), 5);
        assert_eq!(padded.rgba()[8..16], [255, 255, 255, 255, 0, 0, 0, 255]);
    }

    #[test]
    fn the_12_3_inch_screen_may_leave_the_png_unanswered() {
        let bus = MockBus::new();
        bus.respond(|e| match e {
            Event::BulkWrite { data, .. } if plain(data)[0] != CMD_PUSH_PNG => {
                vec![Reply::Bulk(reply(plain(data)[0]))]
            }
            _ => vec![],
        });
        let mut d = screen(&bus, 0x0123);
        d.greet().unwrap();
        d.start().unwrap();
        assert_eq!(commands(&bus)[1..], START);
        assert_eq!(plain(&bus.bulk_writes()[5].1)[8], 80);
        assert_eq!(d.model.brightness(33), 26);
        // The others must answer it.
        let mut d = screen(&bus, 0x0088);
        d.greet().unwrap();
        assert!(matches!(d.start(), Err(DeviceError::Disconnected)));
    }

    #[test]
    fn candela_turns_the_picture_and_off_is_black() {
        let bus = MockBus::new();
        let mut d = started(&bus, 0x0046);
        d.show_frame(&Frame::solid(320, 960, [1, 2, 3])).unwrap();
        d.set_option("rotation", &json!("180")).unwrap();
        assert_eq!(commands(&bus), [0x65; 2], "shown again, turned");
        d.set_option("rotation", &json!("90")).unwrap();
        assert_eq!((d.info().width, d.info().height), (960, 320));
        d.show_frame(&Frame::solid(960, 320, [1, 2, 3])).unwrap();
        d.set_mode(&LcdMode::Off).unwrap();
        assert_eq!(commands(&bus), [0x65; 4]);
        for (_, m) in bus.bulk_writes() {
            let info = jpeg_info(&m[512..]).unwrap();
            assert_eq!((info.width, info.height), (320, 960));
        }
        assert!(d.set_mode(&LcdMode::Device).is_err());
        assert_eq!(d.mode(), Some(LcdMode::Off));
        bus.clear_events();
        d.stop().unwrap();
        assert!(bus.bulk_writes().is_empty());
    }

    #[test]
    fn everything_but_the_seven_commands_is_refused() {
        let bus = MockBus::new();
        let mut d = started(&bus, 0x0088);
        // Golden packets 8: rotation, saved settings, a file, restart.
        let forbidden: [(u8, &[u8]); 4] = [(13, &[2]), (125, &[0x3C, 2]), (40, &[]), (11, &[])];
        for (command, args) in forbidden {
            assert!(d.send(&wrapped(command, args)).is_err(), "{command}");
        }
        for command in 0..=255u8 {
            let allowed = [10, 111, 112, 123, 14].contains(&command);
            let result = d.model.check(&wrapped(command, &[]));
            assert_eq!(result.is_ok(), allowed, "{command}: {result:?}");
            // Arguments they don't have.
            let args = [0, 0, 0, 0, 1];
            assert!(d.send(&wrapped(command, &args)).is_err(), "{command}");
        }
        let too_bright = wrapped(CMD_BRIGHTNESS, &[101]);
        assert!(d.send(&too_bright).is_err());
        let bright = wrapped(CMD_BRIGHTNESS, &[81]);
        assert!(d.model.check(&bright).is_ok());
        assert!(model_for(0x0123).unwrap().check(&bright).is_err());
        // Payloads: only a JPEG of this size, or the transparent PNG.
        let with = |command, len: usize, payload: &[u8]| {
            [&wrapped(command, &(len as u32).to_be_bytes())[..], payload].concat()
        };
        let good = d.picture(&Frame::solid(480, 1920, [3; 3])).unwrap();
        assert!(
            d.model
                .check(&with(CMD_PUSH_JPG, good.len(), &good))
                .is_ok()
        );
        let small = d.jpeg.encode(&Frame::solid(480, 480, [3; 3])).unwrap();
        let png = d.model.clear_layer();
        let opaque = encode_png_rgba(&Frame::solid(480, 1920, [3; 3]), 6);
        for bad in [
            with(CMD_PUSH_JPG, good.len() + 1, &good),
            with(CMD_PUSH_JPG, small.len(), &small),
            with(CMD_PUSH_JPG, png.len(), &png),
            with(CMD_PUSH_PNG, opaque.len(), &opaque),
            with(CMD_PUSH_JPG, 0, &[]),
            [wrapped(CMD_GET_VER, &[]), vec![0]].concat(),
            // Not encrypted: a raw 64-byte message, plain bytes.
            vec![0; 64],
            vec![0x0A; 512],
            vec![],
        ] {
            assert!(d.send(&bad).is_err());
        }
        assert!(bus.bulk_writes().is_empty(), "nothing went out");
    }
}
