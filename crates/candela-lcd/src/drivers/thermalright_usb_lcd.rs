//! Thermalright's cooler screens on raw USB: `87AD:70DB` (most models, 320×240 to
//! 1920×462), `0416:5406` (320×240 and 320×320) and `0416:5408` (the wide Trofeo
//! Vision screens). Live frames only; nothing here is kept by the screen.
//!
//! **Experimental**, untested on real hardware. Written from
//! `docs/protocols/thermalright.md` (sections 2.4, 2.5, 4 and 6 C to E); turning and
//! encoding are shared with the HID screens in [`super::thermalright_screens`].
//!
//! Protocol, on interface 0:
//! - Every screen gets a **hello** first and names its model in the answer. One that
//!   stays silent or names a model outside the description's tables isn't opened: its
//!   size would be a guess.
//! - `87AD:70DB`: a header of 64 bytes and a JPEG or pixels in one transfer, with an
//!   empty transfer behind it when the total is a multiple of 512. No answer.
//! - `0416:5406`: a header of 16 bytes and the pixels; the screen answers with 16
//!   bytes.
//! - `0416:5408`: packets of 512 bytes, 16 of them header, filled up with empty ones
//!   to a multiple of four and written 4096 bytes at a time; the screen answers with
//!   512 bytes.
//! - Five pictures in a row without an answer on those two mean that the screen hangs:
//!   it is opened afresh.
//! - `87AD:70DB` and `0416:5408` fall back to their own picture 2 to 3 s after the last
//!   one, so a still picture goes out again every second.
//!
//! A picture that was cut off leaves the screen waiting for the rest, so the
//! connection counts as gone and is opened afresh.
//!
//! On Windows the screens open only if Windows has given them the WinUSB driver by
//! itself; Candela never installs or swaps one. `0416:5409` and `87CD:70DB` are left
//! alone (section 14 of the description); the disk screen `0402:3922` has a driver of
//! its own ([`super::thermalright_disk_lcd`]).

use super::SupportedLcd;
use super::thermalright_screens::{
    HEADER_LEN, JPEG_LIMIT, JPEG_LIMIT_WIDE, MAGIC, Painter, Panel, Pixels, picture_header,
};
use crate::clock::{Clock, SystemClock};
use crate::device::{
    FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
use crate::frame::Frame;
use crate::transport::usb::NusbBulk;
use crate::transport::{BulkIo, stable_tail};
use candela_core::{DeviceError, DeviceOption, DeviceResult};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "thermalright_usb_lcd";

const HOLDERS: &str = "Thermalright's TRCC may hold the screen; quit it and retry";

const fn entry(vid: u16, pid: u16, name: &'static str) -> SupportedLcd {
    SupportedLcd {
        driver: DRIVER,
        vendor: "Thermalright",
        name,
        vid,
        pid,
        hid_interface: None,
        usb_bulk: true,
        experimental: true,
    }
}

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedLcd] = &[
    entry(0x87AD, 0x70DB, "Cooler screen on raw USB"),
    entry(0x0416, 0x5406, "Small cooler screen on raw USB"),
    entry(0x0416, 0x5408, "Trofeo Vision wide screen"),
];

const EP_IN: u8 = 0x81;
const MAX_FPS: f32 = 30.0;
const DEFAULT_FPS: f32 = 10.0;
const STILL_FRAME: Duration = Duration::from_secs(1);
/// For the hello, its answer and the answer to a picture.
const SHORT_WAIT: Duration = Duration::from_millis(100);
/// `0416:5406`: for the hello and its answer, as the maker's program waits.
const SMALL_HELLO_WAIT: Duration = Duration::from_millis(200);
/// Between the hello of `87AD:70DB` and reading its answer.
const HELLO_PAUSE: Duration = Duration::from_millis(200);
/// `0416:5406`: between opening the screen and its hello.
const SETTLE: Duration = Duration::from_millis(50);
/// For a picture: long, since one that is cut off costs the connection.
const PICTURE_WAIT: Duration = Duration::from_secs(2);
/// Looking for answers that came too late: how long, and at most how many.
const DRAIN_WAIT: Duration = Duration::from_millis(2);
const DRAIN_MAX: usize = 8;
/// Pictures in a row without an answer until a screen that gives them is opened afresh.
const MAX_UNANSWERED: u32 = 5;

/// `0416:5408`: a packet, its header, and the bytes of one write.
const PACKET: usize = 512;
const PACKET_HEAD: usize = 16;
const PACKET_DATA: usize = PACKET - PACKET_HEAD;
const WRITE_BLOCK: usize = 4096;

const JPEG: Pixels = Pixels::Jpeg { limit: JPEG_LIMIT };
const BE: Pixels = Pixels::Rgb565Be;

/// Which of the three protocols a screen speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// `87AD:70DB`.
    Common,
    /// `0416:5406`.
    Small,
    /// `0416:5408`.
    Wide,
}

impl Line {
    pub fn of(vid: u16, pid: u16) -> Option<Self> {
        match (vid, pid) {
            (0x87AD, 0x70DB) => Some(Line::Common),
            (0x0416, 0x5406) => Some(Line::Small),
            (0x0416, 0x5408) => Some(Line::Wide),
            _ => None,
        }
    }

    fn ep_out(self) -> u8 {
        match self {
            Line::Common => 0x01,
            Line::Small => 0x02,
            Line::Wide => 0x09,
        }
    }

    /// The question which model it is.
    pub fn hello(self) -> Vec<u8> {
        match self {
            Line::Common => {
                let mut m = vec![0; 64];
                m[..4].copy_from_slice(&COMMON_MAGIC);
                m[56] = 1;
                m
            }
            Line::Small => {
                let mut m = small_header(0, 1024).to_vec();
                m.resize(16 + 1024, 0);
                m
            }
            Line::Wide => {
                let mut m = vec![0; 2048];
                m[..2].copy_from_slice(&[0x02, 0xFF]);
                m[8] = 1;
                m
            }
        }
    }

    /// Model and sub number in an answer to [`Self::hello`]; `None` for any other
    /// transfer.
    pub fn parse(self, r: &[u8]) -> Option<(u8, u8)> {
        match self {
            Line::Common => (r.len() > 36 && r[24] != 0).then(|| (r[24], r[36])),
            Line::Small => (r.len() > 1 && matches!(r[0], 0x36 | 0x65 | 0x66)).then(|| (r[0], r[1])),
            Line::Wide => {
                if r.len() <= 22 || r[..2] != [0x03, 0xFF] || r[8] != 1 {
                    return None;
                }
                let model = if r[20] <= 3 { 1 } else { r[20] };
                Some((model.saturating_add(64), r[22].saturating_add(1)))
            }
        }
    }

    /// The screen behind a model and sub number; `None` for those that the
    /// description's tables don't have.
    pub fn panel(self, model: u8, sub: u8) -> Option<Panel> {
        match self {
            Line::Common => common_panel(model, sub),
            Line::Small => {
                let (name, size, turn) = match (model, sub) {
                    (0x36, 1) => ("LF21", (320, 240), 90),
                    (0x36, 2) => ("LF22", (320, 240), 90),
                    (0x36, _) => ("LF20", (320, 240), 90),
                    (0x65, _) => ("Frozen Warframe Pro", (320, 320), 0),
                    (0x66, _) => ("Elite Vision", (320, 320), 0),
                    _ => return None,
                };
                Some(Panel::new(name, size, BE, turn))
            }
            Line::Wide => {
                let name = match model {
                    65 => "Trofeo Vision 9.16\"",
                    68 => "6.86\" cooler screen",
                    69 => "Trofeo Vision 11.3\"",
                    _ => return None,
                };
                let pixels = Pixels::Jpeg {
                    limit: JPEG_LIMIT_WIDE,
                };
                common_panel(model, sub).map(|p| Panel { name, pixels, ..p })
            }
        }
    }
}

/// Section 2.4: the size by model and sub number, and how the pictures are turned.
fn common_panel(model: u8, sub: u8) -> Option<Panel> {
    let (name, size) = match (model, sub) {
        (1, 0 | 1) => ("Grand Vision", (480, 480)),
        (1, 48) => ("LM22", (1600, 720)),
        (1, 49) => ("LF14", (1920, 462)),
        (3, _) => ("Core Vision", (480, 480)),
        (4, 0..=7) => ("480×480 cooler screen", (480, 480)),
        (5, _) => ("Mjolnir Vision", (320, 240)),
        (6, 1) => ("Frozen Warframe Ultra", (480, 480)),
        (6, 2) => ("Frozen Vision V2", (480, 480)),
        (7 | 14, 1 | 2) => ("640×480 cooler screen", (640, 480)),
        (9 | 11 | 20, _) => ("854×480 cooler screen", (854, 480)),
        (10 | 16, _) => ("960×540 cooler screen", (960, 540)),
        (12, _) => ("LF167", (800, 480)),
        (13 | 17 | 18, _) => ("960×320 cooler screen", (960, 320)),
        (15, _) => ("640×172 cooler screen", (640, 172)),
        (32, 0 | 1) => {
            return Some(Panel::new("320×320 cooler screen", (320, 320), BE, 0));
        }
        // Raw pixels of this size go out turned; the JPEGs of model 5 don't.
        (50, _) => return Some(Panel::new("Frozen Warframe", (320, 240), BE, 90)),
        (63 | 64, 0..=4) => ("1600×720 cooler screen", (1600, 720)),
        (65 | 66, 0..=5) => ("1920×462 cooler screen", (1920, 462)),
        (68, _) => ("LM24", (1280, 480)),
        (69, 2) => ("LD9", (1920, 440)),
        _ => return None,
    };
    let half_if = |yes: bool| if yes { 180 } else { 0 };
    let turn = match size {
        (480, 480) => half_if(model == 6 || sub == 7),
        (1600, 720) => half_if(sub != 3),
        (1920, _) => half_if(!matches!(sub, 2 | 4) || (model, sub) == (66, 2)),
        (1280, 480) if sub == 2 => 90,
        (960, 320) => half_if(sub == 7),
        (960, 540) => half_if(matches!(sub, 5 | 7)),
        (854 | 800, 480) => half_if(sub == 2),
        _ => 0,
    };
    Some(Panel {
        may_mirror: sub == 0 && matches!(model, 4 | 9 | 11 | 12 | 20),
        ..Panel::new(name, size, JPEG, turn)
    })
}

/// The screen a hello found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub line: Line,
    pub model: u8,
    pub sub: u8,
    pub panel: Panel,
}

const COMMON_MAGIC: [u8; 4] = [0x12, 0x34, 0x56, 0x78];

/// `0416:5406`: the header; `action` 0 is the hello, 1 a picture.
fn small_header(action: u8, len: usize) -> [u8; 16] {
    let mut h = [0; 16];
    h[..8].copy_from_slice(&[0xF5, action, 1, 0, 0xBC, 0xFF, 0xB6, 0xC8]);
    h[12..].copy_from_slice(&(len as u32).to_le_bytes());
    h
}

/// `0416:5408`: how many packets carry `len` bytes, before the empty ones.
fn packet_count(len: usize) -> usize {
    len / PACKET_DATA + 1
}

/// `0416:5408`: the header of packet `index` of a picture of `len` bytes.
fn packet_header(len: usize, index: usize) -> [u8; PACKET_HEAD] {
    let here = len.saturating_sub(index * PACKET_DATA).min(PACKET_DATA);
    let mut h = [0; PACKET_HEAD];
    h[..2].copy_from_slice(&[0x01, 0xFF]);
    h[2..6].copy_from_slice(&(len as u32).to_le_bytes());
    h[6..8].copy_from_slice(&(here as u16).to_le_bytes());
    h[8] = 1;
    h[9..11].copy_from_slice(&(packet_count(len) as u16).to_le_bytes());
    h[11..13].copy_from_slice(&(index as u16).to_le_bytes());
    h
}

impl Screen {
    /// `87AD:70DB`: the header of a picture of `len` bytes.
    fn common_header(&self, len: usize) -> Vec<u8> {
        let sent = self.panel.sent_size();
        // Three models are told something else than their size (section 4 C).
        let size = match (self.model, self.sub) {
            (50, _) => return picture_header(self.panel.pixels, sent, len).to_vec(),
            (68, 0..=2) => return picture_header(self.panel.pixels, (1280, 480), len).to_vec(),
            (68 | 69, _) => (1920, 462),
            _ => sent,
        };
        let command: u32 = match self.panel.pixels {
            Pixels::Jpeg { .. } => 2,
            _ => 3,
        };
        let mut h = COMMON_MAGIC.to_vec();
        for v in [command, size.0, size.1] {
            h.extend(v.to_le_bytes());
        }
        h.resize(56, 0);
        for v in [2, len as u32] {
            h.extend(v.to_le_bytes());
        }
        h
    }

    /// The message that shows `payload`.
    pub fn message(&self, payload: &[u8]) -> Vec<u8> {
        match self.line {
            Line::Common => [&self.common_header(payload.len())[..], payload].concat(),
            Line::Small => [&small_header(1, payload.len())[..], payload].concat(),
            Line::Wide => {
                let count = packet_count(payload.len());
                let mut out = vec![0; count.next_multiple_of(4) * PACKET];
                for (i, packet) in out.chunks_exact_mut(PACKET).take(count).enumerate() {
                    packet[..PACKET_HEAD].copy_from_slice(&packet_header(payload.len(), i));
                    let rest = &payload[i * PACKET_DATA..];
                    let here = &rest[..rest.len().min(PACKET_DATA)];
                    packet[PACKET_HEAD..][..here.len()].copy_from_slice(here);
                }
                out
            }
        }
    }

    /// The allow-list for what goes out after the hello: only a picture of exactly
    /// this screen, its whole header and what it announces.
    pub fn check(&self, message: &[u8]) -> Result<(), String> {
        match self.line {
            Line::Common => {
                let head = if message.starts_with(&MAGIC) {
                    HEADER_LEN
                } else {
                    64
                };
                let (head, payload) = message
                    .split_at_checked(head)
                    .ok_or("shorter than a header")?;
                if head != self.common_header(payload.len()) {
                    return Err("not this screen's picture header".into());
                }
                self.panel.check_payload(payload)
            }
            Line::Small => {
                let (head, payload) = message
                    .split_at_checked(16)
                    .ok_or("shorter than a header")?;
                if head != small_header(1, payload.len()) {
                    return Err("not a picture header".into());
                }
                self.panel.check_payload(payload)
            }
            Line::Wide => {
                let len = message
                    .get(2..6)
                    .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
                    .filter(|len| *len <= JPEG_LIMIT_WIDE)
                    .ok_or("no length, or one over the limit")?;
                let count = packet_count(len);
                if message.len() != count.next_multiple_of(4) * PACKET {
                    return Err(format!("{} bytes for {count} packets", message.len()));
                }
                let mut payload = Vec::with_capacity(len);
                for (i, packet) in message.chunks_exact(PACKET).enumerate() {
                    let data = if i < count {
                        let (head, data) = packet.split_at(PACKET_HEAD);
                        if head != packet_header(len, i) {
                            return Err(format!("packet {i} has another header"));
                        }
                        let (here, rest) = data.split_at((len - payload.len()).min(PACKET_DATA));
                        payload.extend_from_slice(here);
                        rest
                    } else {
                        packet
                    };
                    if data.iter().any(|&b| b != 0) {
                        return Err(format!("packet {i} isn't filled up with zeros"));
                    }
                }
                self.panel.check_payload(&payload)
            }
        }
    }
}

/// Throws away answers that came after nobody waited for them any more, and says
/// whether there were any.
fn drain(bulk: &mut dyn BulkIo) -> bool {
    let mut buf = [0; 1024];
    (0..DRAIN_MAX)
        .take_while(|_| bulk.read(EP_IN, &mut buf, DRAIN_WAIT).is_ok())
        .count()
        > 0
}

/// Asks a screen that was just opened which one it is. The one place a hello goes out.
pub fn identify(bulk: &mut dyn BulkIo, clock: &dyn Clock, line: Line) -> DeviceResult<Screen> {
    drain(bulk);
    let hello = line.hello();
    let out = line.ep_out();
    let mut buf = [0; 1024];
    let answer = match line {
        Line::Small => {
            clock.sleep(SETTLE);
            // This one's answer, 1024 bytes, must already be waited for when the hello
            // goes out.
            bulk.exchange(out, &hello, EP_IN, &mut buf, SMALL_HELLO_WAIT)
        }
        Line::Common | Line::Wide => {
            if bulk.write(out, &hello, SHORT_WAIT)? != hello.len() {
                return Err(DeviceError::Io(
                    "the screen took only part of the hello".into(),
                ));
            }
            if line == Line::Common {
                clock.sleep(HELLO_PAUSE);
            }
            bulk.read(EP_IN, &mut buf, SHORT_WAIT)
        }
    };
    let n = answer.map_err(|e| match e {
        DeviceError::Timeout => DeviceError::Io("the screen didn't say which model it is".into()),
        e => e,
    })?;
    let (model, sub) = line.parse(&buf[..n]).ok_or_else(|| {
        DeviceError::Protocol(format!(
            "the screen gave an answer Candela doesn't know: {:02x?}",
            &buf[..n.min(40)]
        ))
    })?;
    tracing::info!("Thermalright screen: model {model}, sub {sub}");
    let panel = line.panel(model, sub).ok_or_else(|| {
        DeviceError::Unsupported(format!(
            "model {model}, sub {sub}, which Candela doesn't know yet; please report these numbers"
        ))
    })?;
    Ok(Screen {
        line,
        model,
        sub,
        panel,
    })
}

/// An open Thermalright USB screen.
pub struct ThermalrightUsbLcd {
    info: LcdInfo,
    screen: Screen,
    painter: Painter,
    bulk: Box<dyn BulkIo>,
    clock: Arc<dyn Clock>,
    /// The hello was said since the last stop or sleep.
    greeted: bool,
    started: bool,
    mode: Option<LcdMode>,
    /// The last frame shown, not yet turned, and the message it became.
    last: Option<(Frame, Vec<u8>)>,
    sent_at: Option<Instant>,
    /// Pictures in a row whose answer didn't come.
    unanswered: u32,
}

impl ThermalrightUsbLcd {
    /// Builds a driver for a `screen` [`identify`] just found; `info`'s size is set to
    /// its size.
    pub fn new(
        info: LcdInfo,
        screen: Screen,
        bulk: Box<dyn BulkIo>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let mut s = Self {
            info,
            painter: Painter::new(screen.panel),
            screen,
            bulk,
            clock,
            greeted: true,
            started: false,
            mode: None,
            last: None,
            sent_at: None,
            unanswered: 0,
        };
        s.take_size();
        s
    }

    fn take_size(&mut self) {
        (self.info.width, self.info.height) = self.painter.size();
    }

    /// The only way a picture reaches the screen: at most 30 a second, and only what
    /// [`Screen::check`] lets through.
    fn send(&mut self, message: &[u8]) -> DeviceResult<()> {
        if let Some(t) = self.sent_at {
            let gap = Duration::from_secs_f32(1.0 / MAX_FPS);
            let wait = gap.saturating_sub(self.clock.now().saturating_duration_since(t));
            if !wait.is_zero() {
                self.clock.sleep(wait);
            }
        }
        self.screen.check(message).map_err(|why| {
            DeviceError::Protocol(format!(
                "refusing to send {:02x?}: {why}",
                &message[..message.len().min(8)]
            ))
        })?;
        // An answer that came late must not count for this picture.
        if self.unanswered > 0 && drain(self.bulk.as_mut()) {
            self.unanswered = 0;
        }
        match self.screen.line {
            Line::Common => {
                self.write_all(message)?;
                if message.len().is_multiple_of(PACKET) {
                    self.write_all(&[])?;
                }
            }
            Line::Small => self.write_all(message)?,
            Line::Wide => {
                for block in message.chunks(WRITE_BLOCK) {
                    self.write_all(block)?;
                }
            }
        }
        self.sent_at = Some(self.clock.now());
        self.take_answer()
    }

    fn write_all(&mut self, data: &[u8]) -> DeviceResult<()> {
        let out = self.screen.line.ep_out();
        let why = match self.bulk.write(out, data, PICTURE_WAIT) {
            Ok(n) if n == data.len() => return Ok(()),
            Ok(n) => format!("{n} of {} bytes", data.len()),
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(e) => e.to_string(),
        };
        tracing::warn!("{}: a picture was cut off ({why})", self.info.name);
        Err(DeviceError::Disconnected)
    }

    /// Reads the answer to a picture. What it says isn't known, and it may stay out.
    fn take_answer(&mut self) -> DeviceResult<()> {
        let len = match self.screen.line {
            Line::Common => return Ok(()),
            Line::Small => 16,
            Line::Wide => PACKET,
        };
        let mut buf = [0; PACKET];
        match self.bulk.read(EP_IN, &mut buf[..len], SHORT_WAIT) {
            Ok(_) => self.unanswered = 0,
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(_) => self.unanswered += 1,
        }
        if self.unanswered >= MAX_UNANSWERED {
            tracing::warn!(
                "{}: {MAX_UNANSWERED} pictures without an answer",
                self.info.name
            );
            return Err(DeviceError::Disconnected);
        }
        Ok(())
    }

    /// Whether the screen is known to go back to its own picture without new ones.
    fn falls_back(&self) -> bool {
        self.screen.line != Line::Small
    }
}

impl LcdDevice for ThermalrightUsbLcd {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        let format = match self.screen.panel.pixels {
            Pixels::Jpeg { .. } => FrameFormat::Jpeg,
            _ => FrameFormat::Raw,
        };
        LcdCapabilities {
            live: Some(LiveCaps {
                max_fps: MAX_FPS,
                default_fps: DEFAULT_FPS,
                format,
            }),
            has_device_mode: self.falls_back(),
            keepalive_ms: Some(1000),
            notes: vec![
                "Experimental: not yet tested on real hardware.".into(),
                "The screen has no brightness or off setting; when Candela stops, it gets no \
                 more pictures."
                    .into(),
                "On Windows, quit Thermalright's TRCC first: it holds the screen.".into(),
            ],
            ..Default::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        if !self.greeted {
            // Started again, such as after sleep: it must still be the same screen.
            match identify(self.bulk.as_mut(), self.clock.as_ref(), self.screen.line) {
                Ok(found) if found == self.screen => {}
                other => {
                    tracing::warn!("{}: no longer the same: {other:?}", self.info.name);
                    return Err(DeviceError::Disconnected);
                }
            }
        }
        self.greeted = false;
        self.unanswered = 0;
        self.started = true;
        Ok(())
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        if !self.started {
            return Err(DeviceError::Protocol("not started".into()));
        }
        let payload = self.painter.payload(frame)?;
        let message = self.screen.message(&payload);
        self.send(&message)?;
        self.last = Some((frame.clone(), message));
        self.mode = Some(LcdMode::Live);
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        match mode {
            LcdMode::Live => {}
            // Without new pictures its own one returns.
            LcdMode::Device if self.falls_back() => self.last = None,
            other => return Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        }
        self.mode = Some(mode.clone());
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        let now = self.clock.now();
        let fresh = |t: Instant| now.saturating_duration_since(t) < STILL_FRAME;
        if !self.started || self.sent_at.is_some_and(fresh) {
            return Ok(());
        }
        let Some((frame, message)) = self.last.take() else {
            return Ok(());
        };
        let sent = self.send(&message);
        self.last = Some((frame, message));
        sent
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
        let Some((frame, _)) = self.last.take() else {
            return Ok(());
        };
        // On its side now: the next frame comes in the new size.
        if self.started && before == (self.info.width, self.info.height) {
            return self.show_frame(&frame);
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // The screen simply gets no more pictures.
        self.started = false;
        self.last = None;
        Ok(())
    }
}

/// Opens a matched screen: checks that its interface is the described one, which
/// sends nothing, and then asks for its model.
pub fn open(
    dev: nusb::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let line = Line::of(entry.vid, entry.pid)
        .ok_or_else(|| DeviceError::Unsupported(format!("{:04x}:{:04x}", entry.vid, entry.pid)))?;
    let serial = dev.serial_number().map(str::to_string);
    let location = crate::transport::usb::location(&dev);
    let release = dev.device_version();
    // An owner's `0416:5406` gave no answer until it was told its configuration again.
    let mut bulk = match line {
        Line::Small => NusbBulk::open_configured(dev, 0, HOLDERS)?,
        Line::Common | Line::Wide => NusbBulk::open(dev, 0, false, &[], HOLDERS)?,
    };
    let shape = bulk.shape()?;
    if shape.outs() != [line.ep_out()] || !shape.has(EP_IN) {
        return Err(DeviceError::Unsupported(format!(
            "not the USB endpoints Candela knows for this screen: {:02x?}",
            shape.bulk
        )));
    }
    let screen = identify(&mut bulk, &SystemClock, line)?;
    let info = LcdInfo {
        id: format!(
            "{DRIVER}:{:04x}:{:04x}:{}",
            entry.vid,
            entry.pid,
            stable_tail(serial.as_deref(), &location)
        ),
        name: screen.panel.name.into(),
        vendor: entry.vendor.into(),
        driver: DRIVER.into(),
        location,
        serial,
        firmware: (release != 0).then(|| format!("{release:04x}")),
        width: 0,
        height: 0,
        shape: LcdShape::Rectangle,
    };
    let clock = Arc::new(SystemClock);
    Ok(Box::new(ThermalrightUsbLcd::new(
        info,
        screen,
        Box::new(bulk),
        clock,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::mock::{Event, Fail, MockBus, Reply};
    use serde_json::json;

    const LINES: [Line; 3] = [Line::Common, Line::Small, Line::Wide];

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    fn padded(s: &str, len: usize) -> Vec<u8> {
        let mut v = hex(s);
        v.resize(len, 0);
        v
    }

    /// The answer to a hello, by the bytes that name the model.
    fn answer(line: Line, a: u8, b: u8) -> Vec<u8> {
        match line {
            Line::Common => {
                let mut r = vec![0; 1024];
                (r[24], r[36]) = (a, b);
                r
            }
            Line::Small => padded(&format!("{a:02x} {b:02x}"), 1024),
            Line::Wide => {
                let mut r = padded("03 FF 00 00 00 00 00 00 01", 512);
                (r[20], r[22]) = (a, b);
                r
            }
        }
    }

    /// A screen that answers the hello and, where it does that, every picture.
    fn screen(bus: &MockBus, line: Line, a: u8, b: u8) {
        bus.respond(move |e| match e {
            Event::BulkWrite { data, .. } if *data == line.hello() => {
                vec![Reply::Bulk(answer(line, a, b))]
            }
            Event::BulkWrite { data, .. } if line == Line::Small && data.len() > 2000 => {
                vec![Reply::Bulk(vec![0; 16])]
            }
            Event::BulkWrite { data, .. } if line == Line::Wide && data[..2] == [1, 0xFF] => {
                // The first block of a picture carries packet 0.
                (data[11..13] == [0, 0])
                    .then(|| Reply::Bulk(vec![0; 512]))
                    .into_iter()
                    .collect()
            }
            _ => vec![],
        });
    }

    fn opened(bus: &MockBus, line: Line, a: u8, b: u8) -> ThermalrightUsbLcd {
        screen(bus, line, a, b);
        let mut bulk = bus.bulk();
        let found = identify(&mut bulk, bus.clock().as_ref(), line).unwrap();
        let info = LcdInfo {
            id: "test".into(),
            name: found.panel.name.into(),
            vendor: "Thermalright".into(),
            driver: DRIVER.into(),
            location: "mock".into(),
            serial: None,
            firmware: None,
            width: 0,
            height: 0,
            shape: LcdShape::Rectangle,
        };
        ThermalrightUsbLcd::new(info, found, Box::new(bulk), bus.clock())
    }

    fn started(bus: &MockBus, line: Line, a: u8, b: u8) -> ThermalrightUsbLcd {
        let mut d = opened(bus, line, a, b);
        d.start().unwrap();
        bus.clear_events();
        d
    }

    fn picture(d: &ThermalrightUsbLcd) -> Frame {
        Frame::solid(d.info().width, d.info().height, [200, 40, 90])
    }

    fn test_screen(line: Line, model: u8, sub: u8) -> Screen {
        Screen {
            line,
            model,
            sub,
            panel: line.panel(model, sub).unwrap(),
        }
    }

    #[test]
    fn hellos_match_the_golden_packets() {
        // Golden packets 10, 13 and 15.
        let mut common = padded("12 34 56 78", 64);
        common[56] = 1;
        assert_eq!(Line::Common.hello(), common);
        let small = "F5 00 01 00 BC FF B6 C8 00 00 00 00 00 04 00 00";
        assert_eq!(Line::Small.hello(), padded(small, 1040));
        let wide = "02 FF 00 00 00 00 00 00 01";
        assert_eq!(Line::Wide.hello(), padded(wide, 2048));
    }

    #[test]
    fn picture_headers_match_the_golden_packets() {
        // Golden packet 11: a 480×480 JPEG of 1000 bytes.
        let head = |s: &str| {
            let mut h = padded(s, 56);
            h.extend(hex("02 00 00 00"));
            h
        };
        let m = test_screen(Line::Common, 1, 0).message(&[7; 1000]);
        let expected = head("12 34 56 78 02 00 00 00 E0 01 00 00 E0 01 00 00");
        assert_eq!(m[..60], expected);
        assert_eq!(m[60..64], hex("E8 03 00 00"));
        assert_eq!((m.len(), &m[64..]), (1064, &[7; 1000][..]));
        // Golden packet 12: 320×320 pixels.
        let m = test_screen(Line::Common, 32, 0).message(&vec![0; 204_800]);
        let expected = head("12 34 56 78 03 00 00 00 40 01 00 00 40 01 00 00");
        assert_eq!(m[..60], expected);
        assert_eq!(m[60..64], hex("00 20 03 00"));
        assert_eq!(m.len(), 204_864);
        // Golden packet 14.
        let m = test_screen(Line::Small, 0x65, 0).message(&vec![0; 204_800]);
        let expected = hex("F5 01 01 00 BC FF B6 C8 00 00 00 00 00 20 03 00");
        assert_eq!(m[..16], expected);
        let m = test_screen(Line::Small, 0x36, 0).message(&vec![0; 153_600]);
        let expected = hex("F5 01 01 00 BC FF B6 C8 00 00 00 00 00 58 02 00");
        assert_eq!(m[..16], expected);
        // Golden packet 16: three packets, and an empty one.
        let data: Vec<u8> = (0..1000).map(|i| i as u8 | 1).collect();
        let m = test_screen(Line::Wide, 65, 1).message(&data);
        assert_eq!(m.len(), 2048);
        for (i, expected) in [
            "01 FF E8 03 00 00 F0 01 01 03 00 00 00 00 00 00",
            "01 FF E8 03 00 00 F0 01 01 03 00 01 00 00 00 00",
            "01 FF E8 03 00 00 08 00 01 03 00 02 00 00 00 00",
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(m[i * 512..][..16], hex(expected), "packet {i}");
        }
        assert_eq!(m[16..512], data[..496]);
        assert_eq!(m[528..1024], data[496..992]);
        assert_eq!(m[1040..1048], data[992..]);
        assert!(m[1048..].iter().all(|&b| b == 0));
    }

    #[test]
    fn models_that_are_told_something_else_than_their_size() {
        let head = |model, sub| test_screen(Line::Common, model, sub).common_header(1000);
        let long = |s: &[u8]| (s.len(), s[8..16].to_vec());
        // 1920×440 is told 1920×462, and so is model 68 from sub 3 up.
        let told = hex("80 07 00 00 CE 01 00 00");
        assert_eq!(long(&head(69, 2)), (64, told.clone()));
        assert_eq!(long(&head(68, 3)), (64, told));
        // Model 68 up to sub 2 and model 50 take the twenty-byte header.
        let short = "DA DB DC DD 02 00 00 00 00 05 E0 01 02 00 00 00 E8 03 00 00";
        assert_eq!(head(68, 0), hex(short));
        assert_eq!(head(68, 2), hex(short));
        let raw = "DA DB DC DD 02 00 01 00 F0 00 40 01 02 00 00 00 E8 03 00 00";
        assert_eq!(head(50, 0), hex(raw));
    }

    #[test]
    fn answers_name_the_model_and_nothing_else_does() {
        for line in LINES {
            assert_eq!(line.parse(&[]), None);
            assert_eq!(line.parse(&[0; 512]), None);
        }
        let common = answer(Line::Common, 64, 3);
        assert_eq!(Line::Common.parse(&common), Some((64, 3)));
        assert_eq!(Line::Common.parse(&common[..36]), None);
        assert_eq!(Line::Small.parse(&[0x36, 1]), Some((0x36, 1)));
        // Not the same digits as decimal numbers.
        for other in [0x37, 36, 65, 66] {
            assert_eq!(Line::Small.parse(&[other, 1]), None);
        }
        // Up to 3 is the 9.16", then 64 more; sub counts from 1.
        for (byte, model) in [(0, 65), (1, 65), (3, 65), (4, 68), (5, 69)] {
            let r = answer(Line::Wide, byte, 1);
            assert_eq!(Line::Wide.parse(&r), Some((model, 2)));
        }
        for at in [0, 1, 8] {
            let mut r = answer(Line::Wide, 1, 0);
            r[at] ^= 0x40;
            assert_eq!(Line::Wide.parse(&r), None);
        }
        assert!(Line::Wide.parse(&answer(Line::Wide, 255, 255)).is_some());
    }

    #[test]
    fn sizes_and_turns_follow_the_table() {
        let common = |m, s| {
            let p = Line::Common.panel(m, s)?;
            Some((p.width, p.height, p.turn, p.may_mirror))
        };
        for (m, s, expected) in [
            (1, 0, (480, 480, 0, false)),
            (1, 48, (1600, 720, 180, false)),
            (1, 49, (1920, 462, 180, false)),
            (3, 9, (480, 480, 0, false)),
            (4, 0, (480, 480, 0, true)),
            (4, 7, (480, 480, 180, false)),
            (5, 0, (320, 240, 0, false)),
            (6, 1, (480, 480, 180, false)),
            (7, 1, (640, 480, 0, false)),
            (14, 2, (640, 480, 0, false)),
            (9, 0, (854, 480, 0, true)),
            (20, 2, (854, 480, 180, false)),
            (10, 5, (960, 540, 180, false)),
            (11, 1, (854, 480, 0, false)),
            (12, 0, (800, 480, 0, true)),
            (13, 5, (960, 320, 0, false)),
            (18, 7, (960, 320, 180, false)),
            (15, 0, (640, 172, 0, false)),
            (16, 7, (960, 540, 180, false)),
            (32, 1, (320, 320, 0, false)),
            (50, 0, (320, 240, 90, false)),
            (63, 0, (1600, 720, 180, false)),
            (64, 3, (1600, 720, 0, false)),
            (65, 1, (1920, 462, 180, false)),
            (65, 2, (1920, 462, 0, false)),
            (66, 2, (1920, 462, 180, false)),
            (66, 4, (1920, 462, 0, false)),
            (68, 0, (1280, 480, 0, false)),
            (68, 2, (1280, 480, 90, false)),
            (69, 2, (1920, 440, 0, false)),
        ] {
            assert_eq!(common(m, s), Some(expected), "{m}/{s}");
        }
        for (m, s) in [
            (0, 0),
            (1, 2),
            (2, 0),
            (4, 8),
            (6, 0),
            (7, 0),
            (8, 0),
            (32, 2),
            (63, 5),
            (65, 6),
            (67, 0),
            (69, 1),
            (70, 0),
            (255, 0),
        ] {
            assert_eq!(common(m, s), None, "{m}/{s}");
        }
        for (m, bytes) in [(50, BE), (32, BE), (5, JPEG)] {
            assert_eq!(Line::Common.panel(m, 0).unwrap().pixels, bytes);
        }
        for (model, turn) in [(0x36, 90), (0x65, 0), (0x66, 0)] {
            assert_eq!(Line::Small.panel(model, 0).unwrap().turn, turn);
        }
        // The wide line has three of these, with smaller pictures.
        let wide: Vec<u8> = (0..=255)
            .filter(|m| (0..=9).any(|s| Line::Wide.panel(*m, s).is_some()))
            .collect();
        assert_eq!(wide, [65, 68, 69]);
        let limit = JPEG_LIMIT_WIDE;
        let p = Line::Wide.panel(65, 1).unwrap();
        assert_eq!(p.pixels, Pixels::Jpeg { limit });
        assert_eq!(p.name, "Trofeo Vision 9.16\"");
    }

    #[test]
    fn the_hello_goes_out_once_in_the_described_way() {
        for (line, a, wait) in [
            (Line::Common, 1, HELLO_PAUSE),
            (Line::Small, 0x65, SETTLE),
            (Line::Wide, 1, Duration::ZERO),
        ] {
            let bus = MockBus::new();
            // An answer left over from before must not count.
            bus.push_bulk(answer(line, 0x36, 0));
            let mut d = opened(&bus, line, a, 0);
            assert_ne!(d.info().name, "LF20");
            let hello = vec![(line.ep_out(), line.hello())];
            assert_eq!(bus.bulk_writes(), hello);
            assert_eq!(bus.sleeps().iter().sum::<Duration>(), wait);
            d.start().unwrap();
            assert_eq!(bus.bulk_writes(), hello, "not again at the first start");
            // After sleep it is asked again.
            bus.clear_events();
            d.start().unwrap();
            assert_eq!(bus.bulk_writes(), hello);
        }
    }

    #[test]
    fn silent_and_unknown_screens_stay_closed() {
        for line in LINES {
            let bus = MockBus::new();
            let e = identify(&mut bus.bulk(), bus.clock().as_ref(), line).unwrap_err();
            assert!(e.to_string().contains("didn't say"), "{e}");
            assert_eq!(bus.bulk_writes().len(), 1, "asked once");
            let bus = MockBus::new();
            bus.fail_bulk_writes(1, Fail::Short(10));
            assert!(identify(&mut bus.bulk(), bus.clock().as_ref(), line).is_err());
        }
        let bus = MockBus::new();
        screen(&bus, Line::Common, 33, 5);
        let e = identify(&mut bus.bulk(), bus.clock().as_ref(), Line::Common).unwrap_err();
        assert!(e.to_string().contains("model 33, sub 5"), "{e}");
        // Another screen after sleep: opened afresh.
        let bus = MockBus::new();
        let mut d = started(&bus, Line::Common, 1, 0);
        screen(&bus, Line::Common, 5, 0);
        assert!(matches!(d.start(), Err(DeviceError::Disconnected)));
    }

    #[test]
    fn pictures_go_out_as_described() {
        // A 1920×462 screen: one transfer.
        let bus = MockBus::new();
        let mut d = started(&bus, Line::Common, 65, 1);
        assert_eq!((d.info().width, d.info().height), (1920, 462));
        d.show_frame(&picture(&d)).unwrap();
        let writes = bus.bulk_writes();
        let whole = writes[0].1.len();
        assert_eq!(writes[0].0, 0x01);
        assert_eq!(writes.len(), if whole.is_multiple_of(512) { 2 } else { 1 });
        assert_eq!(d.screen.check(&writes[0].1), Ok(()));
        // Nobody waits for an answer there.
        let read = |e: &Event| matches!(e, Event::BulkRead { .. });
        assert!(!bus.events().iter().any(read));

        let bus = MockBus::new();
        let mut d = started(&bus, Line::Small, 0x36, 0);
        d.show_frame(&picture(&d)).unwrap();
        let writes = bus.bulk_writes();
        assert_eq!((writes.len(), writes[0].0), (1, 0x02));
        assert_eq!(writes[0].1.len(), 153_616);
        // RGB565, high byte first: (200, 40, 90).
        assert_eq!(writes[0].1[16..18], [0xC9, 0x4B]);
        assert_eq!(d.unanswered, 0);

        let bus = MockBus::new();
        let mut d = started(&bus, Line::Wide, 1, 0);
        d.show_frame(&picture(&d)).unwrap();
        let writes = bus.bulk_writes();
        let (last, first) = writes.split_last().unwrap();
        assert!(first.iter().all(|(e, w)| (*e, w.len()) == (0x09, 4096)));
        assert!([2048, 4096].contains(&last.1.len()));
        let whole: Vec<u8> = writes.into_iter().flat_map(|(_, w)| w).collect();
        assert_eq!(d.screen.check(&whole), Ok(()));
        assert_eq!(d.unanswered, 0);
    }

    #[test]
    fn a_total_of_whole_packets_gets_an_empty_transfer() {
        let bus = MockBus::new();
        let mut d = started(&bus, Line::Common, 1, 0);
        // A comment in the JPEG makes the total a multiple of 512.
        let mut payload = d.painter.payload(&picture(&d)).unwrap();
        let gap = (payload.len() + 64 + 4).next_multiple_of(512) - (payload.len() + 64);
        let mut comment = vec![0xFF, 0xFE];
        comment.extend(((gap - 2) as u16).to_be_bytes());
        comment.resize(gap, 0);
        payload.splice(2..2, comment);
        let message = d.screen.message(&payload);
        d.send(&message).unwrap();
        let sent: Vec<usize> = bus.bulk_writes().iter().map(|w| w.1.len()).collect();
        assert_eq!(sent, [message.len(), 0]);
    }

    #[test]
    fn a_still_picture_goes_out_again_each_second() {
        for (line, a) in [(Line::Common, 1), (Line::Small, 0x66), (Line::Wide, 5)] {
            let bus = MockBus::new();
            let mut d = started(&bus, line, a, 1);
            d.keepalive().unwrap();
            assert!(bus.bulk_writes().is_empty(), "nothing to show yet");
            d.show_frame(&picture(&d)).unwrap();
            let once = bus.bulk_writes();
            bus.clear_events();
            d.keepalive().unwrap();
            assert!(bus.bulk_writes().is_empty());
            bus.clock().sleep(STILL_FRAME);
            d.keepalive().unwrap();
            assert_eq!(bus.bulk_writes(), once);
            // Its own picture: nothing more goes out.
            bus.clear_events();
            let own = d.set_mode(&LcdMode::Device);
            assert_eq!(own.is_ok(), line != Line::Small);
            assert_eq!(d.capabilities().has_device_mode, own.is_ok());
            if own.is_err() {
                d.stop().unwrap();
            }
            bus.clock().sleep(STILL_FRAME);
            d.keepalive().unwrap();
            assert!(bus.bulk_writes().is_empty());
            assert!(d.set_mode(&LcdMode::Off).is_err());
        }
    }

    #[test]
    fn a_picture_cut_off_or_five_without_an_answer_end_the_connection() {
        for (line, a) in [(Line::Common, 1), (Line::Small, 0x66), (Line::Wide, 1)] {
            for fail in [Fail::Timeout, Fail::Stall, Fail::Short(100)] {
                let bus = MockBus::new();
                let mut d = started(&bus, line, a, 1);
                let frame = picture(&d);
                bus.fail_bulk_writes(1, fail);
                let r = d.show_frame(&frame);
                assert!(matches!(r, Err(DeviceError::Disconnected)), "{fail:?}");
                assert_eq!(bus.bulk_writes().len(), 1, "nothing after the cut");
            }
        }
        let silent = |line, a| {
            let bus = MockBus::new();
            let mut d = started(&bus, line, a, 1);
            bus.respond(|_| vec![]);
            let frame = picture(&d);
            let ok = (0..12).take_while(|_| d.show_frame(&frame).is_ok()).count();
            (bus, d, ok)
        };
        assert_eq!(silent(Line::Wide, 1).2, 4);
        assert_eq!(silent(Line::Small, 0x66).2, 4);
        // The others never give one.
        assert_eq!(silent(Line::Common, 1).2, 12);
        // An answer that comes late shows that the screen lives, but isn't the next's.
        let bus = MockBus::new();
        let mut d = started(&bus, Line::Wide, 1, 1);
        bus.respond(|_| vec![]);
        for _ in 0..12 {
            d.show_frame(&picture(&d)).unwrap();
            assert_eq!(d.unanswered, 1);
            bus.push_bulk(vec![0; 512]);
        }
    }

    #[test]
    fn frames_are_paced_and_rotation_turns_the_drawing() {
        let bus = MockBus::new();
        let mut d = started(&bus, Line::Common, 68, 2);
        assert_eq!((d.info().width, d.info().height), (1280, 480));
        let t = bus.elapsed();
        for _ in 0..4 {
            d.show_frame(&picture(&d)).unwrap();
        }
        assert!(bus.elapsed() - t >= Duration::from_millis(99));
        d.set_option("rotation", &json!("90")).unwrap();
        assert_eq!((d.info().width, d.info().height), (480, 1280));
        d.show_frame(&picture(&d)).unwrap();
        let sent = bus.bulk_writes();
        assert!(
            sent.iter()
                .all(|w| d.screen.check(&w.1) == Ok(()) || w.1.is_empty())
        );
        assert!(d.set_option("mirror", &json!(true)).is_err());
        assert!(d.set_option("brightness", &json!(5)).is_err());
    }

    #[test]
    fn nothing_but_this_screens_pictures_passes() {
        for (line, a) in [(Line::Common, 1), (Line::Small, 0x66), (Line::Wide, 1)] {
            let bus = MockBus::new();
            let mut d = started(&bus, line, a, 1);
            let payload = d.painter.payload(&picture(&d)).unwrap();
            let good = d.screen.message(&payload);
            assert_eq!(d.screen.check(&good), Ok(()));
            // Any other byte anywhere in the header: another command, size or length.
            let head = if line == Line::Common { 64 } else { 16 };
            for at in 0..head {
                for bit in 0..8 {
                    let mut m = good.clone();
                    m[at] ^= 1 << bit;
                    assert!(d.send(&m).is_err(), "{line:?} byte {at} bit {bit}");
                }
            }
            assert!(d.send(&good[..good.len() - 1]).is_err());
            assert!(d.send(&[good.clone(), vec![0]].concat()).is_err());
            assert!(d.send(&line.hello()).is_err());
            assert!(d.send(&[]).is_err());
            // The maker's numbers for a stored logo, firmware, rotation and the like, in
            // the headers of all lines.
            for command in 3..=9 {
                let mut m = padded("12 34 56 78", 64);
                m[4] = command;
                assert!(d.send(&m).is_err());
                let mut m = padded("DA DB DC DD", 20);
                m[12] = command;
                assert!(d.send(&m).is_err());
            }
            for (group, action) in [(1, 2), (1, 3), (1, 4), (0, 0), (2, 1)] {
                assert!(
                    d.send(&padded(&format!("F5 {group:02x} {action:02x}"), 16))
                        .is_err()
                );
            }
            assert!(bus.bulk_writes().is_empty(), "nothing went out");
        }
        // A packet with something behind its data, or in an empty one.
        let bus = MockBus::new();
        let mut d = started(&bus, Line::Wide, 1, 1);
        let payload = d.painter.payload(&picture(&d)).unwrap();
        let mut m = d.screen.message(&payload);
        *m.last_mut().unwrap() = 1;
        assert!(d.send(&m).is_err());
        assert!(bus.bulk_writes().is_empty());
    }
}
