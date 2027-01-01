//! Thermalright's cooler screens on HID: `0416:5302`, one USB id for some twenty
//! products of nine sizes, which say in their answer to a hello which one they are;
//! and a 480×480 one (`0418:5304`, ALi Corp) that has no such question. Live frames
//! only; nothing here is kept by the screen.
//!
//! **Experimental**, untested on real hardware. Two origins:
//! - `0416:5302` follows `docs/protocols/thermalright.md` (sections 2.3, 6B and 7);
//!   what it shares with the raw USB screens is in [`super::thermalright_screens`].
//! - `0418:5304`, and the way frames are cut into reports, are adapted from
//!   linux-thermalright-lcd-control
//!   (<https://github.com/rejeb/linux-thermalright-lcd-control>, commit e249ed9f33,
//!   Apache-2.0, Copyright © 2025 Rejeb Ben Rejeb; rewritten in Rust, see the NOTICE
//!   file of this crate): `src/thermalright_lcd_control/device_controller/display/`
//!   `hid_devices.py`, `display_device.py`, `image_encoder.py` and
//!   `frame_manager.py`. The description leaves that screen as it is.
//!
//! Protocol (one HID interface): every message is cut into 512-byte chunks, each
//! written behind report id 0 (513 bytes), the last one padded with zeros.
//!
//! `0416:5302`:
//! - **Hello**, once, when the screen is opened: a twenty-byte header with command 1.
//!   The answer names the model ([`panel_for`]). Without an answer, or with a model
//!   the description doesn't settle (129 among them), the screen isn't opened:
//!   Candela would only guess its size.
//! - Some Frozen Warframe SE restart on the hello and then say by themselves which
//!   model they are, and hang when they are opened twice. So a unit that went away
//!   during its hello is never asked again while the service runs: it is listened to.
//! - **Picture**: a twenty-byte header with command 2, then the pixels or a JPEG.
//!   Candela sent 22 header bytes here before, with width and height swapped.
//! - Without pictures the screen falls back to its logo after 2 to 3 s, so a still
//!   one goes out again every second.
//!
//! `0418:5304`: an 8-byte header, `69 88`, then `480, 480, 0` (16 bits each,
//! little-endian); RGB565, little-endian, column by column from the left, each from
//! the bottom row up, the top pixel of each column sent as 0; a still picture again
//! every 2 s. No hello.
//!
//! No brightness and no off: the screens' own commands for that are among those
//! Candela must never send. Rotation turns the picture instead.

use super::SupportedLcd;
use super::thermalright_screens::{
    CMD_HELLO, HEADER_LEN, JPEG_LIMIT, JPEG_LIMIT_WIDE, MAGIC, Painter, Panel, Pixels,
    picture_header,
};
use super::rgb565::rgb565_at;
use crate::clock::{Clock, SystemClock};
use crate::device::{
    FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
use crate::frame::Frame;
use crate::transport::hid::{HidapiIo, physical_key};
use crate::transport::{HidIo, stable_tail};
use candela_core::{DeviceError, DeviceOption, DeviceResult};
use hidapi::HidApi;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "thermalright_hid_lcd";

const HOLDERS: &str = "Thermalright's TRCC may hold the screen; quit it and retry";

const fn entry(vid: u16, pid: u16, name: &'static str) -> SupportedLcd {
    SupportedLcd {
        driver: DRIVER,
        vendor: "Thermalright",
        name,
        vid,
        pid,
        hid_interface: None,
        usb_bulk: false,
        experimental: true,
    }
}

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedLcd] = &[
    entry(0x0416, 0x5302, "Cooler screen on HID"),
    entry(0x0418, 0x5304, "480×480 cooler screen"),
];

/// Bytes of a message per HID report, after the report id.
pub const CHUNK: usize = 512;
const REPORT_ID: u8 = 0;
const MAX_FPS: f32 = 30.0;
const DEFAULT_FPS: f32 = 10.0;
/// `0418:5304`: a still picture is sent again this often.
const STILL_FRAME_ALI: Duration = Duration::from_secs(2);
/// `0416:5302`: the same, before the screen falls back to its logo (2 to 3 s).
const STILL_FRAME: Duration = Duration::from_secs(1);

/// How long an answer to the hello may take, how often it is asked, and the pause
/// between two tries.
const HELLO_WAIT: Duration = Duration::from_secs(5);
const HELLO_TRIES: u32 = 3;
const HELLO_PAUSE: Duration = Duration::from_millis(500);
/// Other reports read while waiting for the answer, at most.
const MAX_OTHER_REPORTS: usize = 64;

const LE: Pixels = Pixels::Rgb565Le;
const BE: Pixels = Pixels::Rgb565Be;
const JPEG: Pixels = Pixels::Jpeg { limit: JPEG_LIMIT };

/// The screen a `0416:5302` names in its answer (section 2.3); `None` for a model
/// the description doesn't settle, such as 129.
pub fn panel_for(id: Identity) -> Option<Panel> {
    let new = Panel::new;
    // Those that say so by themselves after a restart are only known as the Frozen
    // Warframe SE, which takes its pictures upright and as they are (section 7).
    if id.volunteered {
        return (id.model == 58 && id.sub == 0)
            .then(|| new("Frozen Warframe SE", (240, 320), LE, 0));
    }
    Some(match (id.model, id.sub) {
        (36, _) => new("AS120 Vision", (240, 240), LE, 0),
        (37, _) => new("240×240 screen", (240, 240), LE, 0),
        (49, _) => new("Frozen Warframe", (320, 240), BE, 90),
        (50 | 51, _) => new("Frozen Warframe", (320, 240), LE, 90),
        (52, _) => new("BA120 Vision", (320, 240), LE, 90),
        (53, 1) => new("LC03", (320, 240), LE, 90),
        (53, _) => new("LF20", (320, 240), LE, 90),
        (54, 1) => new("Fan screen", (360, 360), JPEG, 0),
        (54, 2) => new("LC13", (360, 360), JPEG, 0),
        (54, 3) => new("Core Vision", (360, 360), JPEG, 0),
        (54, 4) => new("Core Vision", (360, 360), LE, 0),
        (54, _) => new("LC5", (360, 360), JPEG, 0),
        (58, 0) => new("Frozen Warframe SE", (320, 240), LE, 90),
        (58, _) => new("LM26", (320, 240), LE, 90),
        (59, sub) => {
            let (name, turn) = match sub {
                0 | 1 => ("LC7", 270),
                4 => ("LC18", 270),
                5 => ("LC9", 90),
                _ => ("LC9", 270),
            };
            // Rows of 176 for 172 pixels.
            Panel {
                margin: 2,
                ..new(name, (640, 172), LE, turn)
            }
        }
        (60, _) => new("LC15", (320, 176), LE, 90),
        (100, _) => new("Frozen Warframe Pro", (320, 320), BE, 0),
        (101, _) => new("Elite Vision", (320, 320), BE, 0),
        (128, sub) => {
            let pixels = Pixels::Jpeg {
                limit: JPEG_LIMIT_WIDE,
            };
            new(
                "Trofeo Vision",
                (1280, 480),
                pixels,
                if sub == 2 { 90 } else { 0 },
            )
        }
        _ => return None,
    })
}

/// What a screen says about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub model: u8,
    pub sub: u8,
    /// It said so by itself after a restart, not in answer to a hello.
    pub volunteered: bool,
}

/// Reads a report as the answer to the hello, or as the eight bytes some units
/// volunteer; behind report id 0 where that leads the buffer.
pub fn parse_identity(buf: &[u8]) -> Option<Identity> {
    let r = if buf.first() == Some(&REPORT_ID) {
        &buf[1..]
    } else {
        buf
    };
    if !r.starts_with(&MAGIC) || r.len() < 8 {
        return None;
    }
    let id = |volunteered| Identity {
        model: r[5],
        sub: r[4],
        volunteered,
    };
    if r.get(12) == Some(&CMD_HELLO) {
        Some(id(false))
    } else if r[6..].iter().all(|&b| b == 0) {
        Some(id(true))
    } else {
        // Such as the speed the fan with a screen reports (8 in byte 12).
        None
    }
}

fn hello() -> [u8; CHUNK] {
    let mut m = [0; CHUNK];
    m[..4].copy_from_slice(&MAGIC);
    m[12] = CMD_HELLO;
    m
}

/// What became of a unit's hello earlier in this run of the service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Past {
    /// It went away: it restarts on a hello and is only listened to from now on.
    Restarted,
    /// It stayed silent: one try is enough the next time.
    Silent,
}

static PAST: Mutex<Vec<(String, Past)>> = Mutex::new(Vec::new());

fn past(unit: &str) -> Option<Past> {
    let list = PAST.lock().unwrap_or_else(|e| e.into_inner());
    list.iter().find(|(u, _)| u == unit).map(|(_, p)| *p)
}

fn remember(unit: &str, what: Option<Past>) {
    let mut list = PAST.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|(u, _)| u != unit);
    list.extend(what.map(|p| (unit.to_string(), p)));
}

/// Waits for a report that names the model, for at most [`HELLO_WAIT`].
fn listen(hid: &mut dyn HidIo, clock: &dyn Clock) -> DeviceResult<Option<Identity>> {
    let deadline = clock.now() + HELLO_WAIT;
    let mut buf = [0; CHUNK + 1];
    for _ in 0..MAX_OTHER_REPORTS {
        let left = deadline.saturating_duration_since(clock.now());
        if left.is_zero() {
            break;
        }
        match hid.read(&mut buf, left) {
            Ok(n) => {
                if let Some(id) = parse_identity(&buf[..n]) {
                    return Ok(Some(id));
                }
            }
            Err(DeviceError::Timeout) => break,
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

/// Asks a `0416:5302` that was just opened which screen it is. `unit` names the
/// device across its restarts (its USB port).
pub fn identify(hid: &mut dyn HidIo, clock: &dyn Clock, unit: &str) -> DeviceResult<Identity> {
    let before = past(unit);
    if before == Some(Past::Restarted) {
        return listen(hid, clock)?.ok_or_else(|| {
            DeviceError::Io(
                "the screen restarted when asked for its model and hasn't said it since, so \
                 Candela leaves it alone"
                    .into(),
            )
        });
    }
    let tries = if before == Some(Past::Silent) {
        1
    } else {
        HELLO_TRIES
    };
    let mut report = [0; CHUNK + 1];
    report[1..].copy_from_slice(&hello());
    for n in 0..tries {
        if n > 0 {
            clock.sleep(HELLO_PAUSE);
        }
        let answer = hid.write(&report).and_then(|()| listen(hid, clock));
        match answer {
            Ok(Some(id)) => {
                remember(unit, None);
                return Ok(id);
            }
            Ok(None) => {}
            Err(DeviceError::Disconnected) => {
                remember(unit, Some(Past::Restarted));
                return Err(DeviceError::Disconnected);
            }
            Err(e) => return Err(e),
        }
    }
    remember(unit, Some(Past::Silent));
    Err(DeviceError::Io(
        "the screen didn't say which model it is".into(),
    ))
}

/// `0418:5304`: the header in front of every frame.
fn ali_header() -> Vec<u8> {
    let le = |v: u16| v.to_le_bytes();
    [[0x69, 0x88], le(480), le(480), le(0)].concat()
}

const ALI_SIZE: u32 = 480;
const ALI_PIXEL_BYTES: usize = (ALI_SIZE * ALI_SIZE * 2) as usize;

/// `0418:5304`: a frame's pixels, RGB565 little-endian, column by column from the
/// left, each from the bottom row up, with the top pixel of each column sent as 0.
pub fn encode_ali(frame: &Frame) -> Vec<u8> {
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let rgba = frame.rgba();
    let mut out = Vec::with_capacity(w * h * 2);
    for x in 0..w {
        for y in (0..h).rev() {
            let v = if y == 0 {
                0
            } else {
                let i = (y * w + x) * 4;
                rgb565_at([rgba[i], rgba[i + 1], rgba[i + 2]], x, y)
            };
            out.extend(v.to_le_bytes());
        }
    }
    out
}

/// Which of the two protocols a screen speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// `0416:5302`, by the answer to its hello.
    Winbond(Panel),
    /// `0418:5304`, 480×480.
    Ali480x480,
}

/// An open Thermalright HID LCD.
pub struct ThermalrightHidLcd {
    info: LcdInfo,
    model: Model,
    painter: Painter,
    hid: Box<dyn HidIo>,
    clock: Arc<dyn Clock>,
    started: bool,
    mode: Option<LcdMode>,
    /// The last frame shown, not yet turned, and the message it became: sent again
    /// while it stays on screen, and made anew when an option turns it.
    last: Option<(Frame, Vec<u8>)>,
    sent_at: Option<Instant>,
}

impl ThermalrightHidLcd {
    /// Builds a driver over any HID transport (tests use [`crate::transport::mock`]).
    /// `info`'s size is set to the model's.
    pub fn new(info: LcdInfo, model: Model, hid: Box<dyn HidIo>, clock: Arc<dyn Clock>) -> Self {
        let panel = match model {
            Model::Winbond(panel) => panel,
            // Only its size and rotation: its pixels are its own.
            Model::Ali480x480 => Panel::new("480×480", (ALI_SIZE, ALI_SIZE), LE, 0),
        };
        let mut s = Self {
            info,
            model,
            painter: Painter::new(panel),
            hid,
            clock,
            started: false,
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

    /// Header and payload of `frame`, turned as chosen.
    fn message(&mut self, frame: &Frame) -> DeviceResult<Vec<u8>> {
        match self.model {
            Model::Winbond(panel) => {
                let payload = self.painter.payload(frame)?;
                let head = picture_header(panel.pixels, panel.sent_size(), payload.len());
                Ok([&head[..], &payload].concat())
            }
            Model::Ali480x480 => {
                let turned = self.painter.turned(frame);
                Ok([ali_header(), encode_ali(&turned)].concat())
            }
        }
    }

    /// The allow-list: only a frame for this screen, its own header followed by
    /// exactly what the header announces, may go out. (The hello goes out in
    /// [`identify`] alone.)
    fn check(&self, message: &[u8]) -> Result<(), String> {
        match self.model {
            Model::Winbond(panel) => {
                let (head, payload) = message
                    .split_at_checked(HEADER_LEN)
                    .ok_or("shorter than a header")?;
                if head != picture_header(panel.pixels, panel.sent_size(), payload.len()) {
                    return Err("not this screen's picture header".into());
                }
                panel.check_payload(payload)
            }
            Model::Ali480x480 => {
                let pixels = message
                    .strip_prefix(&ali_header()[..])
                    .ok_or("not this screen's frame header")?;
                if pixels.len() != ALI_PIXEL_BYTES {
                    return Err(format!(
                        "{} pixel bytes, the screen takes {ALI_PIXEL_BYTES}",
                        pixels.len()
                    ));
                }
                Ok(())
            }
        }
    }

    /// The only way a frame reaches the screen: at most 30 a second, and only what
    /// [`Self::check`] lets through.
    fn send(&mut self, message: &[u8]) -> DeviceResult<()> {
        if let Some(t) = self.sent_at {
            let gap = Duration::from_secs_f32(1.0 / MAX_FPS);
            let wait = gap.saturating_sub(self.clock.now().saturating_duration_since(t));
            if !wait.is_zero() {
                self.clock.sleep(wait);
            }
        }
        self.check(message).map_err(|why| {
            DeviceError::Protocol(format!(
                "refusing to send {:02x?}: {why}",
                &message[..message.len().min(8)]
            ))
        })?;
        let mut report = [0u8; CHUNK + 1];
        for chunk in message.chunks(CHUNK) {
            report[0] = REPORT_ID;
            report[1..=chunk.len()].copy_from_slice(chunk);
            report[chunk.len() + 1..].fill(0);
            if let Err(e) = self.hid.write(&report) {
                return Err(self.write_failed(e));
            }
        }
        self.sent_at = Some(self.clock.now());
        Ok(())
    }

    /// A `0416:5302` that got part of a picture would take the next one's header for
    /// the rest of it, so it counts as gone and is opened afresh (section 7).
    fn write_failed(&self, e: DeviceError) -> DeviceError {
        match self.model {
            Model::Winbond(_) => {
                if !matches!(e, DeviceError::Disconnected) {
                    tracing::warn!("{}: a picture was cut off ({e})", self.info.name);
                }
                DeviceError::Disconnected
            }
            Model::Ali480x480 => e,
        }
    }

    fn still_after(&self) -> Duration {
        match self.model {
            Model::Winbond(_) => STILL_FRAME,
            Model::Ali480x480 => STILL_FRAME_ALI,
        }
    }
}

impl LcdDevice for ThermalrightHidLcd {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        let mut notes = vec!["Experimental: not yet tested on real hardware.".into()];
        let format = match self.painter.panel.pixels {
            Pixels::Jpeg { .. } => FrameFormat::Jpeg,
            _ => {
                let kb = self.info.width * self.info.height * 2 / 1000;
                notes.push(format!(
                    "Frames go out as plain pixels, about {kb} KB each, so how many the \
                     screen shows each second depends on how fast it takes them."
                ));
                FrameFormat::Raw
            }
        };
        notes.push(
            "The screen has no brightness or off setting; when Candela stops, it gets no more \
             pictures."
                .into(),
        );
        notes.push("On Windows, quit Thermalright's TRCC first: it holds the screen.".into());
        LcdCapabilities {
            live: Some(LiveCaps {
                max_fps: MAX_FPS,
                default_fps: DEFAULT_FPS,
                format,
            }),
            keepalive_ms: Some(1000),
            notes,
            ..Default::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        // The hello was said when the screen was opened, and isn't repeated: pictures
        // need none, and a screen that lost its power is opened afresh.
        self.started = true;
        Ok(())
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        if !self.started {
            return Err(DeviceError::Protocol("not started".into()));
        }
        let message = self.message(frame)?;
        self.send(&message)?;
        self.last = Some((frame.clone(), message));
        self.mode = Some(LcdMode::Live);
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        match mode {
            LcdMode::Live => {
                self.mode = Some(LcdMode::Live);
                Ok(())
            }
            other => Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        }
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        let now = self.clock.now();
        let still = self.still_after();
        if !self.started
            || self
                .sent_at
                .is_some_and(|t| now.saturating_duration_since(t) < still)
        {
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
        // The screen simply gets no more frames.
        self.started = false;
        Ok(())
    }
}

/// Opens a matched screen, and asks a `0416:5302` which one it is.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let mut hid = HidapiIo::open(api, info, HOLDERS)?;
    let (model, name) = match (entry.vid, entry.pid) {
        (0x0416, 0x5302) => {
            let id = identify(&mut hid, &SystemClock, &physical_key(info))?;
            tracing::info!("Thermalright screen: model {}, sub {}", id.model, id.sub);
            let panel = panel_for(id).ok_or_else(|| {
                DeviceError::Unsupported(format!(
                    "model {}, sub {}, which Candela doesn't know yet; please report these numbers",
                    id.model, id.sub
                ))
            })?;
            (Model::Winbond(panel), panel.name)
        }
        (0x0418, 0x5304) => (Model::Ali480x480, entry.name),
        (vid, pid) => return Err(DeviceError::Unsupported(format!("{vid:04x}:{pid:04x}"))),
    };
    let serial = info.serial_number().map(str::to_string);
    let location = info.path().to_string_lossy().into_owned();
    let release = info.release_number();
    let lcd_info = LcdInfo {
        id: format!(
            "{DRIVER}:{:04x}:{:04x}:{}",
            entry.vid,
            entry.pid,
            stable_tail(serial.as_deref(), &location)
        ),
        name: name.into(),
        vendor: entry.vendor.into(),
        driver: DRIVER.into(),
        location,
        serial,
        firmware: (release != 0).then(|| format!("{release:04x}")),
        width: 0,
        height: 0,
        shape: LcdShape::Rectangle,
    };
    Ok(Box::new(ThermalrightHidLcd::new(
        lcd_info,
        model,
        Box::new(hid),
        Arc::new(SystemClock),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::mock::{Event, Fail, MockBus, Reply};
    use serde_json::json;

    const fn said(model: u8, sub: u8) -> Identity {
        Identity {
            model,
            sub,
            volunteered: false,
        }
    }

    fn winbond(model: u8, sub: u8) -> Model {
        Model::Winbond(panel_for(said(model, sub)).unwrap())
    }

    fn screen(bus: &MockBus, model: Model) -> ThermalrightHidLcd {
        let info = LcdInfo {
            id: format!("{DRIVER}:test"),
            name: "Test LCD".into(),
            vendor: "Thermalright".into(),
            driver: DRIVER.into(),
            location: "mock".into(),
            serial: None,
            firmware: None,
            width: 0,
            height: 0,
            shape: LcdShape::Rectangle,
        };
        let mut s = ThermalrightHidLcd::new(info, model, Box::new(bus.hid()), bus.clock());
        s.start().unwrap();
        s
    }

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    /// The reports written put together again, padding included (each 513 bytes
    /// behind report id 0).
    fn sent(bus: &MockBus) -> Vec<u8> {
        let mut out = Vec::new();
        for r in bus.hid_writes() {
            assert_eq!((r.len(), r[0]), (CHUNK + 1, REPORT_ID));
            out.extend_from_slice(&r[1..]);
        }
        out
    }

    /// An answer to the hello, as hidraw gives it.
    fn answer(model: u8, sub: u8) -> Vec<u8> {
        let mut r = vec![0; CHUNK];
        r[..4].copy_from_slice(&MAGIC);
        r[4] = sub;
        r[5] = model;
        r[12] = 1;
        r
    }

    /// The hellos among the writes.
    fn hellos(bus: &MockBus) -> usize {
        let wanted = [&[REPORT_ID][..], &hello()].concat();
        bus.hid_writes().iter().filter(|r| **r == wanted).count()
    }

    #[test]
    fn the_hello_names_the_screen() {
        // Golden packet 6.
        assert_eq!(
            hello().to_vec(),
            [
                hex("DA DB DC DD 00 00 00 00 00 00 00 00 01 00 00 00 00 00 00 00"),
                vec![0; 492]
            ]
            .concat()
        );
        let bus = MockBus::new();
        bus.respond(|e| match e {
            Event::HidWrite(_) => {
                // The fan speed of a fan with a screen comes first: no answer.
                let mut speed = answer(54, 40);
                speed[12] = 8;
                vec![Reply::Hid(speed), Reply::Hid(answer(54, 1))]
            }
            _ => vec![],
        });
        let id = identify(&mut bus.hid(), &*bus.clock(), "names").unwrap();
        assert_eq!(id, said(54, 1));
        assert_eq!((hellos(&bus), bus.hid_writes().len()), (1, 1));
        // Behind report id 0, as Windows may give it.
        let with_id = [vec![0], answer(100, 0)].concat();
        assert_eq!(parse_identity(&with_id), Some(said(100, 0)));
        for other in [&[][..], &[0; 64], &answer(3, 0)[..7], &[0xDA, 0xDB]] {
            assert_eq!(parse_identity(other), None);
        }
    }

    #[test]
    fn a_silent_screen_is_asked_three_times_then_given_up() {
        let bus = MockBus::new();
        let ask = || identify(&mut bus.hid(), &*bus.clock(), "silent");
        assert!(matches!(ask(), Err(DeviceError::Io(_))));
        assert_eq!(hellos(&bus), 3);
        assert_eq!(bus.sleeps(), [HELLO_PAUSE; 2]);
        // The next time it is opened: once.
        assert!(ask().is_err());
        assert_eq!(hellos(&bus), 4);
        assert_eq!(bus.hid_writes().len(), 4, "nothing but hellos");
        // It answers now, and is asked as before from then on.
        bus.push_hid(answer(36, 0));
        assert_eq!(ask().unwrap(), said(36, 0));
        assert_eq!(past("silent"), None);
    }

    #[test]
    fn a_screen_that_restarts_on_the_hello_is_only_listened_to_afterwards() {
        let bus = MockBus::new();
        bus.fail_hid_writes(1, Fail::Disconnected);
        let ask = || identify(&mut bus.hid(), &*bus.clock(), "restarts");
        assert!(matches!(ask(), Err(DeviceError::Disconnected)));
        bus.clear_events();
        // Back on the bus it says by itself what it is.
        bus.push_hid(hex("DA DB DC DD 00 3A 00 00"));
        let id = ask().unwrap();
        assert!(id.volunteered);
        let panel = panel_for(id).unwrap();
        assert_eq!(
            (panel.width, panel.height, panel.turn, panel.pixels),
            (240, 320, 0, LE)
        );
        // Silent the next time: still no hello.
        assert!(matches!(ask(), Err(DeviceError::Io(_))));
        assert!(bus.hid_writes().is_empty());
        // No other model is known to do this.
        for (model, sub) in [(58, 1), (128, 0), (52, 0)] {
            assert_eq!(
                panel_for(Identity {
                    model,
                    sub,
                    volunteered: true
                }),
                None
            );
        }
    }

    #[test]
    fn every_model_of_the_table_has_its_size_and_the_others_none() {
        let known = [
            (36, 0, (240, 240), LE, 0),
            (37, 0, (240, 240), LE, 0),
            (49, 0, (320, 240), BE, 90),
            (50, 0, (320, 240), LE, 90),
            (51, 0, (320, 240), LE, 90),
            (52, 0, (320, 240), LE, 90),
            (53, 0, (320, 240), LE, 90),
            (54, 0, (360, 360), JPEG, 0),
            (54, 4, (360, 360), LE, 0),
            (58, 0, (320, 240), LE, 90),
            (59, 0, (640, 172), LE, 270),
            (59, 5, (640, 172), LE, 90),
            (60, 0, (320, 176), LE, 90),
            (100, 0, (320, 320), BE, 0),
            (101, 0, (320, 320), BE, 0),
        ];
        for (model, sub, size, pixels, turn) in known {
            let p = panel_for(said(model, sub)).unwrap();
            assert_eq!(
                ((p.width, p.height), p.pixels, p.turn),
                (size, pixels, turn),
                "model {model}"
            );
        }
        let trofeo = |sub| panel_for(said(128, sub)).unwrap();
        assert_eq!(trofeo(0).sent_size(), (1280, 480));
        assert_eq!(trofeo(2).sent_size(), (480, 1280));
        let models: Vec<u8> = (0..=255)
            .filter(|&m| panel_for(said(m, 0)).is_some())
            .collect();
        assert_eq!(
            models,
            [36, 37, 49, 50, 51, 52, 53, 54, 58, 59, 60, 100, 101, 128],
            "129 stays closed"
        );
    }

    #[test]
    fn pictures_are_their_header_and_pixels_in_512_byte_reports() {
        // Golden packets 8 and 9, with their report counts, and the padded rows.
        for (model, reports, header) in [
            (
                50,
                301,
                "DA DB DC DD 02 00 01 00 F0 00 40 01 02 00 00 00 00 58 02 00",
            ),
            (
                100,
                401,
                "DA DB DC DD 02 00 01 00 F0 00 40 01 02 00 00 00 00 20 03 00",
            ),
            (
                59,
                441,
                "DA DB DC DD 02 00 01 00 F0 00 40 01 02 00 00 00 00 70 03 00",
            ),
        ] {
            let bus = MockBus::new();
            let mut s = screen(&bus, winbond(model, 0));
            let (w, h) = (s.info().width, s.info().height);
            s.show_frame(&Frame::solid(w, h, [255, 255, 255])).unwrap();
            assert_eq!(bus.hid_writes().len(), reports, "model {model}");
            let m = sent(&bus);
            assert_eq!(m[..20], hex(header));
            let end = 20 + u32::from_le_bytes(m[16..20].try_into().unwrap()) as usize;
            assert!(m[end..].iter().all(|&b| b == 0), "padding is zeros");
            // Every pixel is there, the first one too.
            let black = m[20..end].chunks(2).filter(|p| *p == [0, 0]).count();
            assert_eq!(black, if model == 59 { 640 * 4 } else { 0 });
        }
    }

    #[test]
    fn jpeg_screens_get_their_size_in_the_header() {
        for (model, sub, size) in [
            (54, 0, (360, 360)),
            (128, 0, (1280, 480)),
            (128, 2, (480, 1280)),
        ] {
            let bus = MockBus::new();
            let mut s = screen(&bus, winbond(model, sub));
            let (w, h) = (s.info().width, s.info().height);
            s.show_frame(&Frame::solid(w, h, [20, 90, 200])).unwrap();
            let m = sent(&bus);
            assert_eq!(m[..8], hex("DA DB DC DD 02 00 00 00"));
            assert_eq!(m[8..10], (size.0 as u16).to_le_bytes());
            assert_eq!(m[10..12], (size.1 as u16).to_le_bytes());
            let len = u32::from_le_bytes(m[16..20].try_into().unwrap()) as usize;
            let info = crate::encode::jpeg_info(&m[20..20 + len]).unwrap();
            assert_eq!(
                (u32::from(info.width), u32::from(info.height), info.baseline),
                (size.0, size.1, true)
            );
        }
    }

    #[test]
    fn rotation_turns_the_picture_and_the_drawing() {
        let bus = MockBus::new();
        let mut s = screen(&bus, winbond(50, 0));
        // A red pixel at the top left is the last one of the first column.
        let mut rgba = Frame::solid(320, 240, [0, 0, 0]).into_rgba();
        rgba[..3].copy_from_slice(&[255, 0, 0]);
        let f = Frame::from_rgba(320, 240, rgba).unwrap();
        s.show_frame(&f).unwrap();
        let at = |bus: &MockBus| {
            let m = sent(bus);
            let red = m[20..].chunks(2).position(|p| p == [0x00, 0xF8]);
            bus.clear_events();
            red
        };
        assert_eq!(at(&bus), Some(239));
        // Upside down, sent again at once: the first pixel of the last column.
        s.set_option("rotation", &json!("180")).unwrap();
        assert_eq!(at(&bus), Some(319 * 240));
        // On its side: drawn 240×320 from now on, sent as before.
        s.set_option("rotation", &json!("90")).unwrap();
        assert_eq!((s.info().width, s.info().height), (240, 320));
        assert!(bus.hid_writes().is_empty());
        s.show_frame(&Frame::solid(240, 320, [1, 1, 1])).unwrap();
        assert_eq!(bus.hid_writes().len(), 301);
    }

    #[test]
    fn the_480_screen_works_as_before() {
        let (r, g, b, w) = ([255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]);
        let rgb: Vec<u8> = [r, g, b, w, r, g].concat();
        // 3 wide, 2 high: top row red, green, blue; bottom row white, red, green.
        let f = Frame::from_rgb(3, 2, &rgb).unwrap();
        assert_eq!(
            encode_ali(&f),
            [0xFF, 0xFF, 0, 0, 0x00, 0xF8, 0, 0, 0xE0, 0x07, 0, 0],
            "each column bottom up, its top pixel sent as 0"
        );
        let bus = MockBus::new();
        let mut s = screen(&bus, Model::Ali480x480);
        assert_eq!((s.info().width, s.info().height), (480, 480));
        let f = Frame::solid(480, 480, [10, 200, 30]);
        s.show_frame(&f).unwrap();
        assert_eq!(bus.hid_writes().len(), 901);
        let expected = [
            hex("69 88 E0 01 E0 01 00 00"),
            encode_ali(&f),
            vec![0; CHUNK - 8],
        ]
        .concat();
        assert!(sent(&bus) == expected);
        // A still picture again every 2 s, and a failed write is only an error.
        bus.clear_events();
        bus.clock().sleep(Duration::from_secs(1));
        s.keepalive().unwrap();
        assert!(bus.hid_writes().is_empty());
        bus.clock().sleep(Duration::from_secs(1));
        bus.fail_hid_writes(1, Fail::Timeout);
        assert!(matches!(s.keepalive(), Err(DeviceError::Timeout)));
        s.keepalive().unwrap();
        assert!(sent(&bus).ends_with(&expected));
    }

    #[test]
    fn the_allow_list_lets_only_frames_of_this_screen_out() {
        let bus = MockBus::new();
        let mut s = screen(&bus, winbond(50, 0));
        let good = [
            &picture_header(LE, (240, 320), 153_600)[..],
            &vec![0; 153_600],
        ]
        .concat();
        assert!(s.check(&good).is_ok());
        let changed = |at: usize, v: u8| {
            let mut m = good.clone();
            m[at] = v;
            m
        };
        let mut refused = vec![
            [ali_header(), vec![0; ALI_PIXEL_BYTES]].concat(),
            good[..good.len() - 1].to_vec(),
            [&good[..], &[0]].concat(),
            MAGIC.to_vec(),
            Vec::new(),
            hello().to_vec(),
            // The 22-byte header Candela sent before.
            [
                hex("DA DB DC DD 02 00 01 00 40 01 F0 00 02 00 00 00 00 58 02 00 00 00"),
                vec![0; 153_600],
            ]
            .concat(),
        ];
        // Every other command, stored logo, firmware and backlight among them.
        refused.extend((0..=255).filter(|c| *c != 2).map(|c| changed(12, c)));
        // Any other header byte.
        refused.extend((0..20).map(|at| changed(at, good[at] ^ 0x55)));
        for m in &refused {
            assert!(matches!(s.send(m), Err(DeviceError::Protocol(_))));
        }
        assert!(bus.hid_writes().is_empty());
    }

    #[test]
    fn a_still_picture_goes_out_again_before_the_logo_returns() {
        let bus = MockBus::new();
        let mut s = screen(&bus, winbond(100, 0));
        s.keepalive().unwrap();
        assert!(bus.hid_writes().is_empty(), "nothing shown yet");
        s.show_frame(&Frame::solid(320, 320, [1, 2, 3])).unwrap();
        let first = sent(&bus);
        bus.clear_events();
        bus.clock().sleep(Duration::from_millis(500));
        s.keepalive().unwrap();
        assert!(bus.hid_writes().is_empty(), "too soon");
        bus.clock().sleep(Duration::from_millis(500));
        s.keepalive().unwrap();
        assert!(sent(&bus) == first);
        // Stopped: nothing is sent.
        s.stop().unwrap();
        bus.clear_events();
        bus.clock().sleep(Duration::from_secs(5));
        s.keepalive().unwrap();
        assert!(s.show_frame(&Frame::solid(320, 320, [1, 2, 3])).is_err());
        assert!(bus.hid_writes().is_empty());
    }

    #[test]
    fn a_picture_cut_off_means_the_screen_is_opened_afresh() {
        for fail in [Fail::Timeout, Fail::Stall, Fail::Disconnected] {
            let bus = MockBus::new();
            let mut s = screen(&bus, winbond(36, 0));
            bus.fail_hid_writes(1, fail);
            let r = s.show_frame(&Frame::solid(240, 240, [1, 2, 3]));
            assert!(matches!(r, Err(DeviceError::Disconnected)));
        }
    }

    #[test]
    fn frames_are_paced_to_thirty_per_second_and_only_live_mode_exists() {
        let bus = MockBus::new();
        let mut s = screen(&bus, winbond(52, 0));
        let f = Frame::solid(320, 240, [9, 9, 9]);
        s.show_frame(&f).unwrap();
        s.show_frame(&f).unwrap();
        assert_eq!(bus.sleeps(), [Duration::from_secs_f32(1.0 / 30.0)]);
        assert_eq!(s.mode(), Some(LcdMode::Live));
        assert!(s.set_mode(&LcdMode::Live).is_ok());
        for m in [
            LcdMode::Off,
            LcdMode::Device,
            LcdMode::BuiltinWallpaper { index: 0 },
        ] {
            assert!(s.set_mode(&m).is_err());
        }
        let caps = s.capabilities();
        assert!(!caps.brightness && !caps.can_turn_off && !caps.has_device_mode);
        assert_eq!(caps.live.unwrap().format, FrameFormat::Raw);
        assert!(s.set_brightness(50).is_err());
    }
}
