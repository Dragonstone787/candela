//! Turing Smart Screens and the cheap USB "smart screens" that share their
//! protocols (XuanFang): small panels on a USB serial port that show whatever
//! pictures the PC sends, so Candela draws its dashboards for them.
//!
//! Written from notes on the protocols and a recorded session (`docs/research/
//! turing-smart-screens.md`, which names their sources), and not yet tested on real
//! hardware, so the driver is experimental.
//!
//! - A port is only opened when its USB ids and serial number name a screen
//!   ([`SUPPORTED`]); no other port is ever opened or written to.
//! - Only the part of the picture that changed is sent: the box around the
//!   changed pixels (revisions A and B), or runs of changed pixels (revision C).
//! - Nothing is stored in the screens: no flash, no settings, no videos.
//! - A sleeping revision C screen is woken by opening and closing its port; it
//!   comes back as another USB device, which the next rescan opens.

pub mod port;
pub mod protocol;

use self::port::{PortInfo, SerialIo};
use self::protocol::{rev_a, rev_b, rev_c};
use super::rgb565::rgb565_at;
use super::{DetectOptions, DetectedLcd, SupportedLcd, allowed};
use crate::device::{FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps};
use crate::frame::Frame;
use candela_core::{DeviceError, DeviceOption, DeviceResult};
use std::time::{Duration, Instant};

pub const DRIVER: &str = "turing_smart_screen";

/// Which protocol a screen speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Revision {
    A,
    B,
    C,
}

/// How a screen's serial port is recognised.
#[derive(Debug)]
pub struct SupportedSerial {
    pub lcd: SupportedLcd,
    /// The USB serial numbers that tell this screen apart; ports with others
    /// (or none) are left alone.
    pub serials: &'static [&'static str],
    pub revision: Revision,
    /// A revision C screen asleep: opening its port wakes it.
    pub asleep: bool,
}

const fn entry(name: &'static str, vid: u16, pid: u16, serials: &'static [&'static str], revision: Revision, asleep: bool) -> SupportedSerial {
    SupportedSerial {
        lcd: SupportedLcd {
            driver: DRIVER,
            vendor: "Turing",
            name,
            vid,
            pid,
            hid_interface: None,
            usb_bulk: false,
            experimental: true,
        },
        serials,
        revision,
        asleep,
    }
}

const ASLEEP: &[&str] = &["USB7INCH", "CT21INCH", "CT50INCH", "CT88INCH"];
const C_NAME: &str = "Turing Smart Screen 5″, 8.8″ or 2.1″";

/// The screens this driver knows, by USB ids and serial number. Revisions A and
/// B share their ids and differ in the serial number; a revision C screen is a
/// WCH bridge while asleep and a USB gadget (serial number 20080411) awake.
pub static SUPPORTED: &[SupportedSerial] = &[
    entry("Turing Smart Screen 3.5″", 0x1a86, 0x5722, &["USB35INCHIPS", "USB35INCHIPSV2"], Revision::A, false),
    entry("XuanFang 3.5″", 0x1a86, 0x5722, &["2017-2-25"], Revision::B, false),
    entry(C_NAME, 0x1d6b, 0x0106, &["20080411"], Revision::C, false),
    entry(C_NAME, 0x1d6b, 0x0121, &["20080411"], Revision::C, false),
    entry(C_NAME, 0x0525, 0xa4a7, &["20080411"], Revision::C, false),
    entry(C_NAME, 0x1a86, 0xca21, ASLEEP, Revision::C, true),
    entry(C_NAME, 0x1a86, 0xca50, ASLEEP, Revision::C, true),
    entry(C_NAME, 0x1a86, 0xca88, ASLEEP, Revision::C, true),
];

/// The screen a port belongs to, if any: its ids and its serial number must
/// both match.
pub fn match_port(p: &PortInfo) -> Option<&'static SupportedSerial> {
    let serial = p.serial.as_deref().map(str::trim)?;
    SUPPORTED.iter().find(|e| e.lcd.vid == p.vid && e.lcd.pid == p.pid && e.serials.contains(&serial))
}

/// Finds and opens the serial screens: only ports whose ids and serial number
/// match, and not those at `opts.skip_locations`. Sleeping revision C screens
/// are woken and reported as such (they appear at the next rescan).
pub fn detect(opts: &DetectOptions) -> Vec<DetectedLcd> {
    let mut out = Vec::new();
    for p in port::list() {
        let Some(e) = match_port(&p) else {
            continue;
        };
        if opts.skip_locations.contains(&p.path) || !allowed(&e.lcd, opts) {
            continue;
        }
        let result = if e.asleep {
            match port::wake(&p.path) {
                Ok(()) => Err(format!("{} was asleep: Candela woke it up, and it is opened in a few seconds", p.path)),
                Err(err) => Err(format!("{} is asleep and could not be woken: {err}", p.path)),
            }
        } else {
            port::open(&p.path).and_then(|io| TuringScreen::new(io, &p, e)).map(|s| Box::new(s) as Box<dyn LcdDevice>).map_err(|err| err.to_string())
        };
        if let Err(err) = &result {
            tracing::info!("{} at {}: {err}", e.lcd.name, p.path);
        }
        out.push(DetectedLcd {
            supported: &e.lcd,
            location: p.path.clone(),
            result,
        });
    }
    out
}

/// Updates of revision C are cut into messages of about this many bytes.
const UPDATE_BYTES: usize = 32 * 1024;
const TURNS: [&str; 4] = ["0", "90", "180", "270"];

/// One screen on its serial port.
pub struct TuringScreen {
    io: Box<dyn SerialIo>,
    revision: Revision,
    info: LcdInfo,
    /// The panel's own raster, which pictures are turned into.
    native: (u32, u32),
    /// Quarter turns clockwise from the rendered picture to the panel.
    turn: u8,
    model_b: Option<rev_b::Model>,
    model_c: Option<rev_c::Model>,
    /// The picture on the panel, three bytes a pixel in the panel's raster, to
    /// send only what changed. `None`: unknown, so the next frame is sent whole.
    shown: Option<Vec<u8>>,
    brightness: Option<u8>,
    /// Started and not stopped: settings are sent at once, otherwise at start.
    started: bool,
    off: bool,
    seq: u32,
}

impl TuringScreen {
    /// A screen on an opened port. Revision B and C screens are asked what model
    /// they are (they are known by their ids and serial number already).
    pub fn new(mut io: Box<dyn SerialIo>, p: &PortInfo, e: &'static SupportedSerial) -> DeviceResult<Self> {
        let mut name = e.lcd.name.to_string();
        let (mut native, mut round) = ((320, 480), false);
        let (mut model_b, mut model_c) = (None, None);
        match e.revision {
            Revision::A => {}
            Revision::B => {
                io.clear_input()?;
                io.write_all(&rev_b::hello())?;
                let reply = read_reply(io.as_mut(), 10, Duration::from_millis(1000))?;
                // A screen that doesn't answer is taken as the plain model.
                let m = rev_b::parse_hello(&reply).unwrap_or(rev_b::Model { flagship: false, dimmable: false });
                if m.flagship {
                    name = "XuanFang 3.5″ (lit back)".into();
                }
                model_b = Some(m);
            }
            Revision::C => {
                let m = hello_c(io.as_mut())?;
                name = m.name.to_string();
                native = (m.width, m.height);
                round = m.round;
                model_c = Some(m);
            }
        }
        let location = p.path.clone();
        let info = LcdInfo {
            id: format!("{DRIVER}:{}", stable_place(p)),
            name,
            vendor: "Turing".into(),
            driver: DRIVER.into(),
            location,
            serial: p.serial.clone(),
            firmware: model_c.and_then(|m| m.rom).map(|rom| format!("ROM {rom}")),
            width: native.0,
            height: native.1,
            shape: if round { LcdShape::Round } else { LcdShape::Rectangle },
        };
        Ok(Self {
            io,
            revision: e.revision,
            info,
            native,
            turn: 0,
            model_b,
            model_c,
            shown: None,
            brightness: None,
            started: false,
            off: false,
            seq: 0,
        })
    }

    /// Every write to the open screen. After a failed one the screen may still wait
    /// for the rest and would take the next command as pixels, so the port counts as
    /// gone: the service then opens it afresh and starts the screen again.
    fn write(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.io.write_all(data).map_err(|e| {
            tracing::warn!("{} at {}: a write failed ({e}); its port is opened again", self.info.name, self.info.location);
            DeviceError::Disconnected
        })
    }

    /// The rendered picture turned into the panel's raster, three bytes a pixel.
    fn to_panel(&self, frame: &Frame) -> Vec<u8> {
        let (nw, nh) = (self.native.0 as usize, self.native.1 as usize);
        let (fw, fh) = (frame.width() as usize, frame.height() as usize);
        let src = frame.rgba();
        let mut out = vec![0u8; nw * nh * 3];
        for y in 0..nh {
            for x in 0..nw {
                let (sx, sy) = match self.turn {
                    1 => (y, fh - 1 - x),
                    2 => (fw - 1 - x, fh - 1 - y),
                    3 => (fw - 1 - y, x),
                    _ => (x, y),
                };
                let s = (sy * fw + sx) * 4;
                let o = (y * nw + x) * 3;
                out[o..o + 3].copy_from_slice(&src[s..s + 3]);
            }
        }
        out
    }

    /// Sends the box around what changed (revisions A and B).
    fn send_box(&mut self, now: &[u8]) -> DeviceResult<()> {
        let nw = self.native.0 as usize;
        let Some((x0, y0, x1, y1)) = changed_box(self.shown.as_deref(), now, nw) else {
            return Ok(());
        };
        let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
        let mut data = Vec::with_capacity(10 + w * h * 2);
        let big_endian = self.revision == Revision::B;
        if big_endian {
            data.extend_from_slice(&rev_b::bitmap(x0 as u16, y0 as u16, w as u16, h as u16));
        } else {
            data.extend_from_slice(&rev_a::bitmap(x0 as u16, y0 as u16, w as u16, h as u16));
        }
        for y in y0..=y1 {
            for x in x0..=x1 {
                let o = (y * nw + x) * 3;
                let c = rgb565_at([now[o], now[o + 1], now[o + 2]], x, y);
                data.extend_from_slice(&if big_endian { c.to_be_bytes() } else { c.to_le_bytes() });
            }
        }
        self.write(&data)?;
        // The screens need a moment after a picture before the next command.
        std::thread::sleep(Duration::from_millis(if big_endian { 50 } else { 20 }));
        Ok(())
    }

    /// Sends runs of changed pixels in updates of about [`UPDATE_BYTES`], each
    /// followed by the status query (revision C).
    fn send_runs(&mut self, now: &[u8]) -> DeviceResult<()> {
        let Some(model) = self.model_c else {
            return Err(DeviceError::Protocol("no model".into()));
        };
        let bpp = model.pixel_bytes();
        let runs = changed_runs(self.shown.as_deref(), now, self.native.0 as usize);
        let mut pixels: Vec<Vec<u8>> = Vec::with_capacity(runs.len());
        for (start, len) in &runs {
            let mut v = Vec::with_capacity(len * bpp);
            for i in *start..start + len {
                let o = i * 3;
                // Blue, green, red (and a fourth byte on newer firmware).
                v.extend_from_slice(&[now[o + 2], now[o + 1], now[o]]);
                if bpp == 4 {
                    v.push(0xff);
                }
            }
            pixels.push(v);
        }
        let mut batch: Vec<(u32, &[u8])> = Vec::new();
        let mut size = 0;
        // A screen that doesn't answer the status query isn't asked again for
        // the rest of this picture.
        let mut ask = true;
        for (i, (start, _)) in runs.iter().enumerate() {
            batch.push((*start as u32, &pixels[i]));
            size += pixels[i].len() + 5;
            if size >= UPDATE_BYTES || i + 1 == runs.len() {
                let msg = rev_c::update(&batch, bpp, self.seq);
                self.seq = self.seq.wrapping_add(1);
                self.write(&msg)?;
                if ask {
                    match self.status()? {
                        Some(true) => {
                            self.write(&msg)?;
                            ask = self.status()?.is_some();
                        }
                        Some(false) => {}
                        None => ask = false,
                    }
                }
                batch.clear();
                size = 0;
            }
        }
        Ok(())
    }

    /// Asks whether the last update must be sent again; `None` without an answer.
    fn status(&mut self) -> DeviceResult<Option<bool>> {
        self.io.clear_input()?;
        self.write(&rev_c::command(rev_c::QUERY_STATUS, &[]))?;
        let reply = read_reply(self.io.as_mut(), 1024, Duration::from_millis(1000))?;
        Ok((!reply.is_empty()).then(|| rev_c::wants_resend(&reply)))
    }

    fn apply_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        match self.revision {
            Revision::A => self.write(&rev_a::brightness(percent)),
            Revision::B => {
                let m = self.model_b.unwrap_or(rev_b::Model { flagship: false, dimmable: false });
                self.write(&rev_b::brightness(m, percent))
            }
            Revision::C => self.write(&rev_c::brightness(percent)),
        }
    }

    /// A black picture, sent whole: what the screen shows once Candela lets go.
    fn black(&mut self) -> DeviceResult<()> {
        self.shown = None;
        let frame = Frame::solid(self.info.width, self.info.height, [0, 0, 0]);
        self.show_frame(&frame)
    }
}

/// The part of a port's place that stays when the screen is plugged in again:
/// the port's name (revision C screens come back under another one, so their
/// first one is not kept either way).
fn stable_place(p: &PortInfo) -> String {
    let base = p.path.rsplit(['/', '\\']).next().unwrap_or(&p.path);
    format!("{:04x}:{:04x}:{base}", p.vid, p.pid)
}

/// HELLO until the screen says which model it is (it may need a few tries
/// after waking).
fn hello_c(io: &mut dyn SerialIo) -> DeviceResult<rev_c::Model> {
    let mut last = String::new();
    for _ in 0..3 {
        io.clear_input()?;
        io.write_all(&rev_c::hello())?;
        let reply = read_reply(io, 64, Duration::from_millis(1000))?;
        if let Some(m) = rev_c::parse_hello(&reply) {
            return Ok(m);
        }
        last = String::from_utf8_lossy(&reply).trim_end_matches('\0').to_string();
    }
    Err(DeviceError::Protocol(if last.is_empty() {
        "the screen didn't answer".into()
    } else {
        format!("unknown screen model {last:?}")
    }))
}

/// Reads up to `want` bytes: waits up to `timeout` for the first, then takes
/// what follows within 50 ms.
fn read_reply(io: &mut dyn SerialIo, want: usize, timeout: Duration) -> DeviceResult<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut out = Vec::new();
    let mut buf = [0u8; 1024];
    while out.len() < want {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let wait = if out.is_empty() { left } else { left.min(Duration::from_millis(50)) };
        let n = io.read(&mut buf, wait)?;
        if n == 0 {
            if out.is_empty() {
                continue;
            }
            break;
        }
        out.extend_from_slice(&buf[..n.min(want - out.len())]);
    }
    Ok(out)
}

/// The box `(x0, y0, x1, y1)` (inclusive) around the pixels that differ between
/// two pictures of `width` pixels a row (three bytes each); everything when the
/// old one is unknown, `None` when nothing changed.
fn changed_box(old: Option<&[u8]>, now: &[u8], width: usize) -> Option<(usize, usize, usize, usize)> {
    let height = now.len() / 3 / width;
    let Some(old) = old.filter(|o| o.len() == now.len()) else {
        return Some((0, 0, width - 1, height - 1));
    };
    let mut b: Option<(usize, usize, usize, usize)> = None;
    for y in 0..height {
        let row = y * width * 3;
        if old[row..row + width * 3] == now[row..row + width * 3] {
            continue;
        }
        let px = |x: usize| old[row + x * 3..row + x * 3 + 3] != now[row + x * 3..row + x * 3 + 3];
        let first = (0..width).find(|&x| px(x)).unwrap_or(0);
        let last = (0..width).rev().find(|&x| px(x)).unwrap_or(width - 1);
        b = Some(match b {
            None => (first, y, last, y),
            Some((x0, y0, x1, _)) => (x0.min(first), y0, x1.max(last), y),
        });
    }
    b
}

/// The runs `(first pixel, count)` of changed pixels, row by row; a single
/// unchanged pixel between two changes joins them (cheaper than a new run).
/// Everything, a row a run, when the old picture is unknown.
fn changed_runs(old: Option<&[u8]>, now: &[u8], width: usize) -> Vec<(usize, usize)> {
    let height = now.len() / 3 / width;
    let mut runs = Vec::new();
    let Some(old) = old.filter(|o| o.len() == now.len()) else {
        return (0..height).map(|y| (y * width, width)).collect();
    };
    for y in 0..height {
        let row = y * width;
        let mut x = 0;
        while x < width {
            let differs = |x: usize| {
                let o = (row + x) * 3;
                old[o..o + 3] != now[o..o + 3]
            };
            if !differs(x) {
                x += 1;
                continue;
            }
            let start = x;
            let mut end = x;
            while end + 1 < width && (differs(end + 1) || (end + 2 < width && differs(end + 2))) {
                end += 1;
            }
            runs.push((row + start, end - start + 1));
            x = end + 1;
        }
    }
    runs
}

impl LcdDevice for TuringScreen {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        let mut notes = vec![
            "Candela sends only the part of the picture that changed; the screen stores nothing.".to_string(),
            "Turn the picture under Options when the screen is mounted on its side.".to_string(),
        ];
        if self.revision == Revision::C {
            notes.push("When Candela lets go, the screen shows black.".into());
        }
        LcdCapabilities {
            live: Some(LiveCaps {
                max_fps: 10.0,
                default_fps: 4.0,
                format: FrameFormat::Raw,
            }),
            can_turn_off: true,
            brightness: true,
            notes,
            ..LcdCapabilities::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.off = false;
        self.started = true;
        self.io.clear_input()?;
        match self.revision {
            Revision::A => {
                // The panel draws in its own (portrait) orientation; Candela turns
                // the pictures itself.
                self.write(&rev_a::orientation(0, self.native.0 as u16, self.native.1 as u16))?;
                self.write(&rev_a::command(rev_a::SCREEN_ON, 0, 0, 0, 0))?;
            }
            Revision::B => self.write(&rev_b::orientation(false))?,
            Revision::C => {
                // Stop the screen's own videos and pictures, then take pictures.
                self.write(&rev_c::command(rev_c::STOP_VIDEO, &[]))?;
                self.write(&rev_c::command(rev_c::STOP_MEDIA, &[]))?;
                read_reply(self.io.as_mut(), 1024, Duration::from_millis(500))?;
                self.write(&rev_c::command(rev_c::PRE_UPDATE, &[]))?;
            }
        }
        if let Some(b) = self.brightness {
            self.apply_brightness(b)?;
        }
        Ok(())
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        if frame.width() != self.info.width || frame.height() != self.info.height {
            return Err(DeviceError::Protocol(format!(
                "frame is {}×{}, the screen takes {}×{}",
                frame.width(),
                frame.height(),
                self.info.width,
                self.info.height
            )));
        }
        let now = self.to_panel(frame);
        let sent = match self.revision {
            Revision::A | Revision::B => self.send_box(&now),
            Revision::C => self.send_runs(&now),
        };
        // Cut off, parts of it may show: the next picture goes whole.
        self.shown = sent.is_ok().then_some(now);
        sent
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        let percent = percent.min(100);
        self.brightness = Some(percent);
        if self.off || !self.started { Ok(()) } else { self.apply_brightness(percent) }
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        match mode {
            LcdMode::Live => {
                if self.off {
                    self.off = false;
                    if self.revision == Revision::A {
                        self.write(&rev_a::command(rev_a::SCREEN_ON, 0, 0, 0, 0))?;
                    }
                    self.apply_brightness(self.brightness.unwrap_or(100))?;
                }
                Ok(())
            }
            LcdMode::Off => {
                self.off = true;
                if self.revision == Revision::A {
                    self.write(&rev_a::command(rev_a::SCREEN_OFF, 0, 0, 0, 0))
                } else {
                    self.apply_brightness(0)
                }
            }
            other => Err(DeviceError::Unsupported(format!("{other:?}"))),
        }
    }

    fn mode(&self) -> Option<LcdMode> {
        Some(if self.off { LcdMode::Off } else { LcdMode::Live })
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![DeviceOption::choice(
            "turn",
            "Turn the picture",
            "Degrees clockwise, for a screen mounted on its side or upside down.",
            &TURNS,
            TURNS[self.turn as usize],
            TURNS[0],
        )]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if key != "turn" {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        }
        let v = value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string());
        let Some(turn) = TURNS.iter().position(|t| *t == v) else {
            return Err(DeviceError::Protocol(format!("turn must be one of {}", TURNS.join(", "))));
        };
        self.turn = turn as u8;
        let (w, h) = self.native;
        (self.info.width, self.info.height) = if turn % 2 == 1 { (h, w) } else { (w, h) };
        self.shown = None;
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.started = false;
        match self.revision {
            // Revision A turns its backlight off and keeps it for the next start.
            Revision::A => self.write(&rev_a::command(rev_a::SCREEN_OFF, 0, 0, 0, 0)),
            Revision::B | Revision::C => self.black(),
        }
    }
}

#[cfg(test)]
mod tests;
