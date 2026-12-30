//! Lian Li AIO pump-head LCDs on HID: HydroShift LCD (`0416:7398`, RGB `7399`,
//! TL `739A`), Galahad II LCD (`7391`) and Galahad II Vision (`7395`). All have a
//! 480×480 screen and the same protocol.
//!
//! **Experimental**, untested on real hardware. Adapted from lian-li-linux
//! `crates/lianli-devices/src/hydroshift_lcd/` (Copyright (c) 2026 sgtaziz, MIT licence,
//! see the NOTICE file of this crate): report formats, the start-up sequence and its
//! delays, acknowledgement handling and the LCD health check and reset are theirs.
//!
//! Protocol (HID, one interface, report id first):
//! - A-command, report 1, 64 bytes: `01 cmd 00 00 00 len data..` (handshake `81`
//!   returns fan/pump rpm and coolant temperature, firmware `86`, reset `8E`).
//! - B-command, report 2, 1024 bytes: `02 cmd size(4, BE) packet#(3, BE) len(2, BE)
//!   payload(<=1013)`: LCD control `0C` (`[mode, brightness, rotation, 0, 0, 0, 0,
//!   fps]`, mode 1 = host frames, 4 = settings, 0 = the AIO's own screen), JPEG frame
//!   `0E`, LCD-available check `17`.
//! - Input reports up to 512 bytes; status (`81`) replies interleave with others.
//!
//! The screen shares the AIO's connection and start-up with the Galahad II's lighting
//! ([`super::lianli_aio`], [`super::lianli_aio_lighting`]); a frame and its
//! acknowledgement are one exchange, so lighting commands never split a frame. The
//! pump and fan speed commands share this interface too: on the Galahad II LCD and
//! Vision they are fan-control channels of the lighting device
//! ([`super::lianli_aio_fans`]), sent only once the user chooses a mode for them;
//! otherwise cooling stays under the AIO's own (or the motherboard's) control.

use super::SupportedLcd;
use super::lianli_aio::{self, AioConn};
pub use super::lianli_aio::{Status, a_command, b_command};
#[cfg(test)]
use super::lianli_aio::{
    CMD_GET_FIRMWARE, FIRMWARE_ATTEMPTS, REPORT_A, SETTINGS_DELAY, SETTLE, parse_status,
};
use super::lianli_aio::{
    B_HEADER, B_LEN, CMD_HANDSHAKE, CMD_LCD_AVAILABLE, CMD_LCD_CONTROL, CMD_RESET_DEVICE,
    CMD_SEND_JPEG, INPUT_LEN, READ_TIMEOUT, REPORT_B,
};
use crate::clock::{Clock, SystemClock};
use crate::device::{
    FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
use crate::encode::{JpegEncoder, JpegSettings, Subsampling};
use crate::frame::{Fit, Frame};
use crate::transport::hid::{HidapiIo, physical_key};
use crate::transport::{HidIo, stable_tail};
use candela_core::{DeviceError, DeviceOption, DeviceResult, OptionKind};
use hidapi::HidApi;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "lianli_hid_lcd";

pub(crate) const HOLDERS: &str = "L-Connect 3 or lian-li-linux may hold the AIO; quit it and retry";

const fn entry(pid: u16, name: &'static str) -> SupportedLcd {
    SupportedLcd {
        driver: DRIVER,
        vendor: "Lian Li",
        name,
        vid: 0x0416,
        pid,
        hid_interface: None,
        usb_bulk: false,
        experimental: true,
    }
}

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedLcd] = &[
    entry(0x7398, "HydroShift LCD"),
    entry(0x7399, "HydroShift LCD RGB"),
    entry(0x739A, "HydroShift LCD TL"),
    entry(0x7391, "Galahad II LCD"),
    entry(0x7395, "Galahad II Vision"),
];

pub const SIZE: u32 = 480;
/// lian-li-linux's frame-rate cap for this family.
const MAX_FPS: u8 = 24;
const DEFAULT_FPS: f32 = 10.0;

const MODE_LOCAL_UI: u8 = 0;
const MODE_APPLICATION: u8 = 1;
const MODE_SETTING: u8 = 4;

const ACK_TIMEOUT: Duration = Duration::from_millis(20);
const HANDSHAKE_INTERVAL: Duration = Duration::from_secs(1);
const HANDSHAKE_READ: Duration = Duration::from_millis(20);
const HEALTH_INTERVAL: Duration = Duration::from_secs(2);
const RECOVERY_COOLDOWN: Duration = Duration::from_secs(2);
const UNAVAILABLE_THRESHOLD: u32 = 3;
/// Resets in a row (the LCD never reporting itself available in between) before
/// the screen gives up resetting the AIO: a reset may disturb the pump and fans too,
/// and an LCD that stays unavailable is not helped by more of them.
const MAX_RESETS: u32 = 5;
/// After each reset in a row the next waits twice as long, from
/// [`RECOVERY_COOLDOWN`] up to this.
const RESET_BACKOFF_MAX: Duration = Duration::from_secs(60);
const RESET_READS: u32 = 20;
const AFTER_RESET: Duration = Duration::from_millis(500);
const COOLANT_MAX_AGE: Duration = Duration::from_secs(5);

/// JPEG settings: lian-li-linux sends libjpeg-turbo output at quality 85, 4:2:0, which
/// numbers components 1-2-3, within a 150 KiB payload limit.
pub const JPEG: JpegSettings = JpegSettings {
    quality: 85,
    subsampling: Subsampling::S420,
    jfif_component_ids: true,
    max_bytes: Some(153_600),
};

/// The LCD-control payload.
pub fn lcd_control(mode: u8, brightness: u8, rotation: u8, fps: u8) -> [u8; 8] {
    [mode, brightness.min(100), rotation & 3, 0, 0, 0, 0, fps]
}

/// What to do when Candela stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OnStop {
    DeviceScreen,
    KeepFrame,
    Off,
}

impl OnStop {
    const CHOICES: [(&'static str, OnStop); 3] = [
        ("AIO's own screen", OnStop::DeviceScreen),
        ("Keep last frame", OnStop::KeepFrame),
        ("Screen off", OnStop::Off),
    ];

    fn label(self) -> &'static str {
        Self::CHOICES.iter().find(|c| c.1 == self).map_or("", |c| c.0)
    }
}

/// An open HydroShift LCD / Galahad II LCD.
pub struct LianLiHidLcd {
    info: LcdInfo,
    conn: AioConn,
    clock: Arc<dyn Clock>,
    jpeg: JpegEncoder,
    brightness: u8,
    rotation: u8,
    fps: u8,
    on_stop: OnStop,
    started: bool,
    screen_off: bool,
    mode: Option<LcdMode>,
    status_queried_at: Option<Instant>,
    health_checked_at: Option<Instant>,
    recovery_at: Option<Instant>,
    unavailable: u32,
    /// [`MAX_RESETS`] were reached, and that was reported since the screen started.
    gave_up: bool,
    /// The connection's epoch when the LCD settings last went out
    /// ([`AioConn::epoch`]).
    epoch: u64,
    last_jpeg: Option<Vec<u8>>,
}

impl LianLiHidLcd {
    /// A screen on a handle of its own (not shared with the AIO's lighting).
    pub fn new(info: LcdInfo, hid: Box<dyn HidIo>, clock: Arc<dyn Clock>) -> Self {
        // Its product id isn't known here: only the screen's reports go out.
        let conn = AioConn::private(&info.name, 0, hid, Arc::clone(&clock));
        Self::with_connection(info, conn, clock)
    }

    /// A screen on a shared AIO connection.
    pub(crate) fn with_connection(info: LcdInfo, conn: AioConn, clock: Arc<dyn Clock>) -> Self {
        Self {
            info,
            conn,
            clock,
            jpeg: JpegEncoder::new(JPEG),
            brightness: 50,
            rotation: 0,
            fps: MAX_FPS,
            on_stop: OnStop::DeviceScreen,
            started: false,
            screen_off: false,
            mode: None,
            status_queried_at: None,
            health_checked_at: None,
            recovery_at: None,
            unavailable: 0,
            gave_up: false,
            epoch: 0,
            last_jpeg: None,
        }
    }

    /// Sends a B-command and waits for its acknowledgement as one exchange: every
    /// packet of a frame goes out before anything else may use the connection.
    fn send_b(&self, cmd: u8, data: &[u8], ack_wait: Duration) -> DeviceResult<()> {
        let mut io = self.conn.io();
        for p in b_command(cmd, data) {
            io.write(&p)?;
        }
        io.read_ack(ack_wait);
        Ok(())
    }

    fn control(&self, mode: u8) -> DeviceResult<()> {
        let b = if self.screen_off { 0 } else { self.brightness };
        let payload = lcd_control(mode, b, self.rotation, self.fps);
        self.send_b(CMD_LCD_CONTROL, &payload, READ_TIMEOUT)
    }

    /// Whether the LCD reports itself available; `None` without a reply.
    fn lcd_available(&self) -> DeviceResult<Option<bool>> {
        let mut io = self.conn.io();
        let mut p = [0u8; B_LEN];
        p[0] = REPORT_B;
        p[1] = CMD_LCD_AVAILABLE;
        io.write(&p)?;
        let mut buf = [0u8; B_LEN];
        for _ in 0..64 {
            let n = match io.read(&mut buf, READ_TIMEOUT) {
                Ok(n) => n,
                // No reply means nothing is wrong (as in lian-li-linux).
                Err(DeviceError::Timeout) => {
                    io.no_reply();
                    return Ok(None);
                }
                Err(e) => return Err(e),
            };
            if n >= 2 && buf[1] == CMD_LCD_AVAILABLE {
                let len = u16::from_be_bytes([buf[9], buf[10]]);
                return Ok(Some(len == 1 && buf[B_HEADER] == 0));
            }
        }
        Err(DeviceError::Protocol("no LCD-available reply".into()))
    }

    fn reset_device(&self) -> bool {
        let reset = {
            let mut io = self.conn.io();
            if let Err(e) = io.write(&a_command(CMD_RESET_DEVICE, &[])) {
                tracing::warn!("{}: reset failed: {e}", self.info.name);
                return false;
            }
            let mut buf = [0u8; INPUT_LEN];
            let mut reset = false;
            for _ in 0..RESET_READS {
                let n = match io.read(&mut buf, READ_TIMEOUT) {
                    Ok(n) => n,
                    Err(e) => {
                        tracing::warn!("{}: reset reply: {e}", self.info.name);
                        return false;
                    }
                };
                if n > lianli_aio::A_HEADER && buf[1] == CMD_RESET_DEVICE {
                    reset = buf[lianli_aio::A_HEADER] == 1;
                    break;
                }
            }
            reset
        };
        if reset {
            // The AIO may have changed its lighting too.
            self.conn.note_reset();
        }
        reset
    }

    /// Resets since the LCD last reported itself available, also by this AIO's
    /// screen before it was started or opened again.
    fn resets(&self) -> u32 {
        self.conn.lcd_resets().load(Ordering::SeqCst)
    }

    /// The settings and picture again, for an AIO that may have lost them (it was
    /// reset, or the PC woke).
    fn apply_again(&mut self) -> DeviceResult<()> {
        let Some(mode) = self.mode.clone() else {
            return Ok(());
        };
        self.set_mode(&mode)?;
        if mode == LcdMode::Live
            && let Some(jpeg) = &self.last_jpeg
        {
            self.send_b(CMD_SEND_JPEG, jpeg, ACK_TIMEOUT)?;
        }
        Ok(())
    }

    /// The pause after a recovery before the next check: [`RECOVERY_COOLDOWN`],
    /// doubled for every reset in a row, at most [`RESET_BACKOFF_MAX`].
    fn cooldown(&self) -> Duration {
        RECOVERY_COOLDOWN
            .saturating_mul(1 << self.resets().min(10))
            .min(RESET_BACKOFF_MAX)
    }

    /// lian-li-linux's LCD health check: after three failed checks in a row, reset the
    /// device and re-apply the LCD settings. Returns true when it recovered.
    ///
    /// Unlike lian-li-linux's, the resets are bounded: each one in a row waits twice
    /// as long as the last, and after [`MAX_RESETS`] without the LCD reporting itself
    /// available the screen stops resetting the AIO (and reports it once, as an
    /// error); frames keep going out, and only an LCD that comes back starts the
    /// count again.
    fn check_and_recover(&mut self) -> DeviceResult<bool> {
        let now = self.clock.now();
        if self
            .recovery_at
            .is_some_and(|t| now.duration_since(t) < self.cooldown())
        {
            return Ok(false);
        }
        match self.lcd_available() {
            Ok(Some(true)) => {
                let resets = self.conn.lcd_resets().swap(0, Ordering::SeqCst);
                if resets > 0 {
                    tracing::info!(
                        "{}: LCD available again after {resets} reset(s)",
                        self.info.name
                    );
                }
                self.unavailable = 0;
                self.gave_up = false;
                return Ok(false);
            }
            Ok(None) => {
                self.unavailable = 0;
                return Ok(false);
            }
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Ok(Some(false)) | Err(_) => {}
        }
        self.unavailable += 1;
        if self.unavailable < UNAVAILABLE_THRESHOLD {
            return Ok(false);
        }
        self.unavailable = 0;
        if self.resets() >= MAX_RESETS {
            if self.gave_up {
                return Ok(false);
            }
            self.gave_up = true;
            tracing::error!(
                "{}: LCD still not available after {MAX_RESETS} resets; no more resets until it \
                 recovers",
                self.info.name
            );
            return Err(DeviceError::Protocol(format!(
                "the LCD stays unavailable after {MAX_RESETS} resets of the AIO"
            )));
        }
        let resets = self.conn.lcd_resets().fetch_add(1, Ordering::SeqCst) + 1;
        tracing::warn!(
            "{}: LCD not available, resetting the device ({resets} of at most {MAX_RESETS} in a row)",
            self.info.name
        );
        self.recovery_at = Some(self.clock.now());
        if self.reset_device() {
            self.clock.sleep(AFTER_RESET);
            self.control(MODE_APPLICATION)?;
            self.epoch = self.conn.epoch();
            Ok(true)
        } else {
            Ok(self.control(MODE_APPLICATION).is_ok())
        }
    }
}

impl LcdDevice for LianLiHidLcd {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        LcdCapabilities {
            live: Some(LiveCaps {
                max_fps: MAX_FPS as f32,
                default_fps: DEFAULT_FPS,
                format: FrameFormat::Jpeg,
            }),
            can_turn_off: true,
            has_device_mode: true,
            brightness: true,
            keepalive_ms: Some(1000),
            notes: vec![
                "Experimental: not yet tested on real hardware.".into(),
                "Start-up takes about 12 s: the AIO needs time to settle after it is opened."
                    .into(),
                "Pump and fan control share this USB interface. Candela leaves them to the AIO \
                 unless you choose a mode for them in Fan control (Galahad II LCD and Vision). \
                 Don't run L-Connect 3 or lian-li-linux at the same time."
                    .into(),
                "Returning to the AIO's own screen when Candela stops is untested.".into(),
            ],
            ..Default::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        // Settle, firmware, handshake: shared with the AIO's lighting, so it runs
        // once per connection (or this waits while the lighting runs it).
        self.conn.initialize(&|| false)?;
        if self.info.firmware.is_none() {
            self.info.firmware = self.conn.firmware();
        }
        self.status_queried_at = Some(self.clock.now());
        // A screen turned off when it last stopped lights up again.
        self.screen_off = false;
        let epoch = self.conn.epoch();
        match self.control(MODE_APPLICATION) {
            Ok(()) => {}
            // The connection is dead: the screen is opened afresh.
            Err(e @ (DeviceError::Timeout | DeviceError::Disconnected)) => return Err(e),
            Err(e) => tracing::warn!("{}: LCD settings failed: {e}", self.info.name),
        }
        self.epoch = epoch;
        self.started = true;
        self.mode = Some(LcdMode::Live);
        self.recovery_at = Some(self.clock.now());
        self.health_checked_at = Some(self.clock.now());
        self.gave_up = false;
        Ok(())
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        if !self.started {
            return Err(DeviceError::Protocol("not started".into()));
        }
        if self.mode != Some(LcdMode::Live) {
            self.set_mode(&LcdMode::Live)?;
        }
        let jpeg = if frame.width() == SIZE && frame.height() == SIZE {
            self.jpeg.encode(frame)?
        } else {
            self.jpeg.encode(&frame.resized(SIZE, SIZE, Fit::Cover))?
        };
        self.send_b(CMD_SEND_JPEG, &jpeg, ACK_TIMEOUT)?;
        self.last_jpeg = Some(jpeg);
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        self.brightness = percent.min(100);
        if self.started {
            self.control(MODE_SETTING)?;
        }
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        match mode {
            LcdMode::Live => {
                self.screen_off = false;
                self.control(MODE_APPLICATION)?;
            }
            LcdMode::Device => {
                self.screen_off = false;
                self.control(MODE_LOCAL_UI)?;
            }
            LcdMode::Off => {
                self.screen_off = true;
                self.control(MODE_SETTING)?;
            }
            other => return Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        }
        self.mode = Some(mode.clone());
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        let now = self.clock.now();
        if self
            .status_queried_at
            .is_none_or(|t| now.duration_since(t) >= HANDSHAKE_INTERVAL)
        {
            self.status_queried_at = Some(now);
            let mut io = self.conn.io();
            io.write(&a_command(CMD_HANDSHAKE, &[]))?;
            let mut buf = [0u8; INPUT_LEN];
            // The reply updates the shared status as it is read.
            if let Err(DeviceError::Timeout) = io.read(&mut buf, HANDSHAKE_READ) {
                io.no_reply();
            }
        }
        let epoch = self.conn.epoch();
        if epoch != self.epoch {
            self.apply_again()?;
            self.epoch = epoch;
        }
        if self.mode == Some(LcdMode::Live)
            && self
                .health_checked_at
                .is_none_or(|t| now.duration_since(t) >= HEALTH_INTERVAL)
        {
            self.health_checked_at = Some(now);
            if self.check_and_recover()? {
                tracing::info!("{}: LCD recovered", self.info.name);
                if let Some(jpeg) = self.last_jpeg.clone() {
                    self.send_b(CMD_SEND_JPEG, &jpeg, ACK_TIMEOUT)?;
                }
            }
        }
        Ok(())
    }

    fn readings(&self) -> Vec<(String, f32)> {
        let Some(s) = self.conn.status() else {
            return Vec::new();
        };
        if self.clock.now().duration_since(s.at) > COOLANT_MAX_AGE {
            return Vec::new();
        }
        let mut out = vec![
            ("aio.pump_rpm".to_string(), s.pump_rpm as f32),
            ("aio.fan_rpm".to_string(), s.fan_rpm as f32),
        ];
        // 1.0 °C with both rpm at 0 is the start-up placeholder.
        let placeholder = s.coolant_temp == 1.0 && s.fan_rpm == 0 && s.pump_rpm == 0;
        if s.coolant_valid && s.coolant_temp > 0.0 && !placeholder {
            out.push(("aio.coolant_temp".to_string(), s.coolant_temp));
        }
        out
    }

    fn options(&self) -> Vec<DeviceOption> {
        let choice = |key: &str, label: &str, help: &str, options: &[&str], value: &str, default: &str| {
            DeviceOption {
                key: key.into(),
                label: label.into(),
                help: help.into(),
                kind: OptionKind::Choice {
                    options: options.iter().map(|s| s.to_string()).collect(),
                },
                value: value.into(),
                default: default.into(),
                group: None,
                on_device: false,
                for_now: false,
            }
        };
        let rot = (self.rotation as u16 * 90).to_string();
        let shape = match self.info.shape {
            LcdShape::Round => "Round",
            LcdShape::Rectangle => "Square",
        };
        vec![
            choice(
                "rotation",
                "Rotation",
                "Rotates the picture in the AIO (degrees clockwise).",
                &["0", "90", "180", "270"],
                &rot,
                "0",
            ),
            choice(
                "shape",
                "Screen shape",
                "Pick Round if your pump head has a round screen, so dashboards stay inside it.",
                &["Square", "Round"],
                shape,
                "Square",
            ),
            choice(
                "on_stop",
                "When Candela stops",
                "What the screen shows after Candela exits.",
                &OnStop::CHOICES.map(|c| c.0),
                self.on_stop.label(),
                OnStop::DeviceScreen.label(),
            ),
        ]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let opt = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let v = opt.check(value)?;
        let s = v.as_str().unwrap_or_default();
        match key {
            "rotation" => {
                self.rotation = (s.parse::<u16>().unwrap_or(0) / 90) as u8;
                if self.started {
                    self.control(MODE_SETTING)?;
                }
            }
            "shape" => {
                self.info.shape = if s == "Round" {
                    LcdShape::Round
                } else {
                    LcdShape::Rectangle
                };
            }
            "on_stop" => {
                self.on_stop = OnStop::CHOICES
                    .iter()
                    .find(|c| c.0 == s)
                    .map_or(OnStop::DeviceScreen, |c| c.1);
            }
            _ => unreachable!("checked above"),
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        let r = match self.on_stop {
            OnStop::DeviceScreen => self.set_mode(&LcdMode::Device),
            OnStop::Off => self.set_mode(&LcdMode::Off),
            OnStop::KeepFrame => Ok(()),
        };
        self.started = false;
        r
    }
}

/// Opens one matched HID interface, or joins the AIO's connection when its lighting
/// already holds it (one handle per AIO).
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let conn = lianli_aio::connect(&physical_key(info), entry.name, entry.pid, Arc::clone(&clock), || {
        HidapiIo::open(api, info, HOLDERS).map(|h| Box::new(h) as Box<dyn HidIo>)
    })?;
    let serial = info.serial_number().map(str::to_string);
    let location = info.path().to_string_lossy().into_owned();
    let lcd_info = LcdInfo {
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
        width: SIZE,
        height: SIZE,
        shape: LcdShape::Rectangle,
    };
    Ok(Box::new(LianLiHidLcd::with_connection(lcd_info, conn, clock)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::mock::{Event, MockBus, Reply};

    fn info() -> LcdInfo {
        LcdInfo {
            id: "lianli_hid_lcd:test".into(),
            name: "HydroShift LCD".into(),
            vendor: "Lian Li".into(),
            driver: DRIVER.into(),
            location: "mock".into(),
            serial: None,
            firmware: None,
            width: SIZE,
            height: SIZE,
            shape: LcdShape::Rectangle,
        }
    }

    fn status_reply() -> Vec<u8> {
        // fan 600 rpm, pump 2400 rpm, coolant valid, 37.5 °C.
        vec![REPORT_A, CMD_HANDSHAKE, 0, 0, 0, 7, 0x02, 0x58, 0x09, 0x60, 1, 37, 5]
    }

    /// An AIO that answers firmware, handshake and every B-command.
    fn aio(bus: &MockBus) {
        bus.respond(|e| match e {
            Event::HidWrite(p) if p[0] == REPORT_A && p[1] == CMD_GET_FIRMWARE => vec![
                Reply::Hid(vec![REPORT_A, CMD_GET_FIRMWARE, 0, 0, 0, 3, b'1', b'.', b'6']),
                Reply::Hid(vec![REPORT_A, CMD_GET_FIRMWARE, 0, 0, 0, 4, b'2', b'0', b'2', b'5']),
            ],
            Event::HidWrite(p) if p[0] == REPORT_A && p[1] == CMD_HANDSHAKE => {
                vec![Reply::Hid(status_reply())]
            }
            Event::HidWrite(p) if p[0] == REPORT_B && p[1] == CMD_LCD_CONTROL => {
                vec![Reply::Hid(vec![REPORT_B, CMD_LCD_CONTROL])]
            }
            _ => vec![],
        });
    }

    fn started(bus: &MockBus) -> LianLiHidLcd {
        aio(bus);
        let mut l = LianLiHidLcd::new(info(), Box::new(bus.hid()), bus.clock());
        l.start().unwrap();
        bus.clear_events();
        l
    }

    #[test]
    fn report_formats() {
        let a = a_command(CMD_HANDSHAKE, &[]);
        assert_eq!(a.len(), 64);
        assert_eq!(&a[..6], &[0x01, 0x81, 0, 0, 0, 0]);
        let a = a_command(0x8B, &[0x00, 55]);
        assert_eq!(&a[..8], &[0x01, 0x8B, 0, 0, 0, 2, 0x00, 55]);
        let data: Vec<u8> = (0..2100u32).map(|i| i as u8).collect();
        let b = b_command(CMD_SEND_JPEG, &data);
        assert_eq!(b.len(), 3);
        assert_eq!(&b[0][..11], &[0x02, 0x0E, 0, 0, 0x08, 0x34, 0, 0, 0, 0x03, 0xF5]);
        assert_eq!(&b[1][6..11], &[0, 0, 1, 0x03, 0xF5]);
        assert_eq!(&b[2][6..11], &[0, 0, 2, 0, 74]);
        assert_eq!(b[0][11], 0);
        assert_eq!(b[1][11], (1013 % 256) as u8);
        let joined: Vec<u8> = b
            .iter()
            .flat_map(|p| {
                let n = u16::from_be_bytes([p[9], p[10]]) as usize;
                p[11..11 + n].to_vec()
            })
            .collect();
        assert_eq!(joined, data);
        let empty = b_command(CMD_LCD_AVAILABLE, &[]);
        assert_eq!(empty.len(), 1);
        assert_eq!(&empty[0][..11], &[0x02, 0x17, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(lcd_control(1, 150, 6, 24), [1, 100, 2, 0, 0, 0, 0, 24]);
    }

    #[test]
    fn status_parsing() {
        let s = parse_status(&status_reply(), Instant::now()).unwrap();
        assert_eq!((s.fan_rpm, s.pump_rpm), (600, 2400));
        assert!(s.coolant_valid);
        assert_eq!(s.coolant_temp, 37.5);
        let mut short = status_reply();
        short.pop();
        assert!(parse_status(&short, Instant::now()).is_none());
        assert!(parse_status(&[1, 0x81, 0, 0, 0, 3, 1, 2, 3], Instant::now()).is_none());
    }

    #[test]
    fn start_follows_the_vendor_sequence_and_delays() {
        let bus = MockBus::new();
        aio(&bus);
        let mut l = LianLiHidLcd::new(info(), Box::new(bus.hid()), bus.clock());
        l.start().unwrap();
        let ev = bus.events();
        // 10 s settle before anything is written.
        assert_eq!(ev[0], Event::Sleep(SETTLE));
        let writes = bus.hid_writes();
        assert_eq!(writes[0][..2], [REPORT_A, CMD_GET_FIRMWARE]);
        assert_eq!(writes[1][..2], [REPORT_A, CMD_HANDSHAKE]);
        assert_eq!(writes[2][..2], [REPORT_B, CMD_LCD_CONTROL]);
        assert_eq!(writes[2].len(), 1024);
        assert_eq!(&writes[2][11..19], &lcd_control(MODE_APPLICATION, 50, 0, 24));
        assert_eq!(writes.len(), 3);
        // 2 s pause between the handshake and the LCD settings.
        let sleeps = bus.sleeps();
        assert_eq!(sleeps, vec![SETTLE, SETTINGS_DELAY]);
        assert_eq!(l.info().firmware.as_deref(), Some("1.6"));
        let r = l.readings();
        assert!(r.contains(&("aio.coolant_temp".into(), 37.5)));
        assert!(r.contains(&("aio.pump_rpm".into(), 2400.0)));
    }

    #[test]
    fn firmware_retries_are_bounded() {
        let bus = MockBus::new(); // Silent device.
        let mut l = LianLiHidLcd::new(info(), Box::new(bus.hid()), bus.clock());
        l.start().unwrap();
        let fw_writes = bus
            .hid_writes()
            .iter()
            .filter(|w| w[1] == CMD_GET_FIRMWARE)
            .count();
        assert_eq!(fw_writes, FIRMWARE_ATTEMPTS as usize);
        // Every read inside a wait is at most 100 ms.
        assert!(bus.events().iter().all(|e| match e {
            Event::HidRead { timeout, .. } => *timeout <= READ_TIMEOUT,
            _ => true,
        }));
        assert!(l.info().firmware.is_none());
    }

    #[test]
    fn frames_are_chunked_jpegs_with_a_short_ack_wait() {
        let bus = MockBus::new();
        let mut l = started(&bus);
        let frame = Frame::solid(SIZE, SIZE, [10, 200, 30]);
        l.show_frame(&frame).unwrap();
        let writes = bus.hid_writes();
        assert!(writes.iter().all(|w| w.len() == 1024 && w[..2] == [REPORT_B, CMD_SEND_JPEG]));
        let total = u32::from_be_bytes(writes[0][2..6].try_into().unwrap()) as usize;
        let jpeg: Vec<u8> = writes
            .iter()
            .flat_map(|p| {
                let n = u16::from_be_bytes([p[9], p[10]]) as usize;
                p[11..11 + n].to_vec()
            })
            .collect();
        assert_eq!(jpeg.len(), total);
        let info = crate::encode::jpeg_info(&jpeg).unwrap();
        assert_eq!((info.width, info.height), (480, 480));
        assert_eq!(info.components, vec![(1, 2, 2), (2, 1, 1), (3, 1, 1)]);
        let mut d = jpeg_decoder::Decoder::new(&jpeg[..]);
        let px = d.decode().unwrap();
        assert!(px[1] > 180 && px[0] < 40, "{:?}", &px[..3]);
        // No reply: the ack wait gives up after 20 ms.
        let reads: Vec<Duration> = bus
            .events()
            .iter()
            .filter_map(|e| match e {
                Event::HidRead { timeout, .. } => Some(*timeout),
                _ => None,
            })
            .collect();
        assert_eq!(reads, vec![ACK_TIMEOUT]);
        // Status replies don't count as the ack; the next reply does.
        bus.clear_events();
        bus.push_hid(status_reply());
        bus.push_hid(vec![REPORT_B, CMD_SEND_JPEG]);
        bus.push_hid(vec![REPORT_B, 0x55]);
        l.show_frame(&frame).unwrap();
        assert_eq!(bus.pending_hid(), 1);
    }

    #[test]
    fn brightness_rotation_and_modes() {
        let bus = MockBus::new();
        let mut l = started(&bus);
        l.set_brightness(80).unwrap();
        l.set_option("rotation", &serde_json::json!("180")).unwrap();
        l.set_mode(&LcdMode::Off).unwrap();
        l.set_mode(&LcdMode::Live).unwrap();
        l.set_mode(&LcdMode::Device).unwrap();
        let payloads: Vec<Vec<u8>> = bus.hid_writes().iter().map(|w| w[11..19].to_vec()).collect();
        assert_eq!(
            payloads,
            vec![
                lcd_control(MODE_SETTING, 80, 0, 24).to_vec(),
                lcd_control(MODE_SETTING, 80, 2, 24).to_vec(),
                lcd_control(MODE_SETTING, 0, 2, 24).to_vec(),
                lcd_control(MODE_APPLICATION, 80, 2, 24).to_vec(),
                lcd_control(MODE_LOCAL_UI, 80, 2, 24).to_vec(),
            ]
        );
        assert!(l.set_mode(&LcdMode::BuiltinWallpaper { index: 0 }).is_err());
        assert!(l.set_option("rotation", &serde_json::json!("45")).is_err());
        l.set_option("shape", &serde_json::json!("Round")).unwrap();
        assert_eq!(l.info().shape, LcdShape::Round);
    }

    #[test]
    fn health_check_resets_after_three_failures_and_resends_the_frame() {
        let bus = MockBus::new();
        let mut l = started(&bus);
        l.show_frame(&Frame::solid(SIZE, SIZE, [1, 2, 3])).unwrap();
        let unavailable = {
            let mut r = vec![0u8; 12];
            r[0] = REPORT_B;
            r[1] = CMD_LCD_AVAILABLE;
            r[10] = 1;
            r[11] = 1; // Not available.
            r
        };
        let u = unavailable.clone();
        bus.respond(move |e| match e {
            Event::HidWrite(p) if p[0] == REPORT_B && p[1] == CMD_LCD_AVAILABLE => {
                vec![Reply::Hid(u.clone())]
            }
            Event::HidWrite(p) if p[0] == REPORT_A && p[1] == CMD_RESET_DEVICE => {
                vec![Reply::Hid(vec![REPORT_A, CMD_RESET_DEVICE, 0, 0, 0, 1, 1])]
            }
            Event::HidWrite(p) if p[0] == REPORT_A && p[1] == CMD_HANDSHAKE => {
                vec![Reply::Hid(status_reply())]
            }
            _ => vec![],
        });
        bus.clear_events();
        for _ in 0..3 {
            bus.clock().sleep(HEALTH_INTERVAL);
            l.keepalive().unwrap();
        }
        let cmds: Vec<(u8, u8)> = bus.hid_writes().iter().map(|w| (w[0], w[1])).collect();
        let checks = cmds.iter().filter(|c| **c == (REPORT_B, CMD_LCD_AVAILABLE)).count();
        assert_eq!(checks, 3);
        let reset_at = cmds.iter().position(|c| *c == (REPORT_A, CMD_RESET_DEVICE)).unwrap();
        // After the reset: 500 ms pause, LCD settings, then the last frame again.
        assert_eq!(cmds[reset_at + 1], (REPORT_B, CMD_LCD_CONTROL));
        assert!(cmds[reset_at + 2..].iter().all(|c| *c == (REPORT_B, CMD_SEND_JPEG)));
        assert!(bus.sleeps().contains(&AFTER_RESET));
        // A healthy LCD resets the counter.
        let mut ok = vec![0u8; 12];
        ok[0] = REPORT_B;
        ok[1] = CMD_LCD_AVAILABLE;
        ok[10] = 1;
        bus.respond(move |e| match e {
            Event::HidWrite(p) if p[1] == CMD_LCD_AVAILABLE => vec![Reply::Hid(ok.clone())],
            _ => vec![],
        });
        bus.clear_events();
        for _ in 0..5 {
            bus.clock().sleep(HEALTH_INTERVAL);
            l.keepalive().unwrap();
        }
        assert!(!bus.hid_writes().iter().any(|w| w[1] == CMD_RESET_DEVICE));
    }

    #[test]
    fn resets_are_bounded_and_back_off() {
        let bus = MockBus::new();
        let mut l = started(&bus);
        let mut unavailable = vec![0u8; 12];
        unavailable[0] = REPORT_B;
        unavailable[1] = CMD_LCD_AVAILABLE;
        unavailable[10] = 1;
        unavailable[11] = 1;
        let u = unavailable.clone();
        bus.respond(move |e| match e {
            Event::HidWrite(p) if p[0] == REPORT_B && p[1] == CMD_LCD_AVAILABLE => vec![Reply::Hid(u.clone())],
            Event::HidWrite(p) if p[0] == REPORT_A && p[1] == CMD_RESET_DEVICE => {
                vec![Reply::Hid(vec![REPORT_A, CMD_RESET_DEVICE, 0, 0, 0, 1, 1])]
            }
            Event::HidWrite(p) if p[0] == REPORT_A && p[1] == CMD_HANDSHAKE => vec![Reply::Hid(status_reply())],
            _ => vec![],
        });
        bus.clear_events();
        // An LCD that never comes back, checked every second for ten minutes.
        let t0 = bus.clock().now();
        let mut reset_times = Vec::new();
        let mut errors = 0;
        for _ in 0..600 {
            bus.clock().sleep(Duration::from_secs(1));
            let before = bus.hid_writes().iter().filter(|w| w[1] == CMD_RESET_DEVICE).count();
            if l.keepalive().is_err() {
                errors += 1;
            }
            if bus.hid_writes().iter().filter(|w| w[1] == CMD_RESET_DEVICE).count() > before {
                reset_times.push(bus.clock().now().duration_since(t0));
            }
        }
        assert_eq!(reset_times.len(), MAX_RESETS as usize, "{reset_times:?}");
        assert_eq!(errors, 1, "giving up is reported once");
        let gaps: Vec<Duration> = reset_times.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(gaps.windows(2).all(|g| g[1] > g[0]), "growing gaps: {gaps:?}");
        // A restart of the screen allows no more.
        l.stop().unwrap();
        l.start().unwrap();
        bus.clear_events();
        for _ in 0..600 {
            bus.clock().sleep(Duration::from_secs(1));
            let _ = l.keepalive();
        }
        assert!(!bus.hid_writes().iter().any(|w| w[1] == CMD_RESET_DEVICE));
        // Once it reports itself available, the count starts again.
        let mut ok = vec![0u8; 12];
        ok[0] = REPORT_B;
        ok[1] = CMD_LCD_AVAILABLE;
        ok[10] = 1;
        let fine = ok.clone();
        bus.respond(move |e| match e {
            Event::HidWrite(p) if p[1] == CMD_LCD_AVAILABLE => vec![Reply::Hid(fine.clone())],
            Event::HidWrite(p) if p[0] == REPORT_A && p[1] == CMD_HANDSHAKE => vec![Reply::Hid(status_reply())],
            _ => vec![],
        });
        for _ in 0..70 {
            bus.clock().sleep(Duration::from_secs(1));
            l.keepalive().unwrap();
        }
        assert_eq!((l.resets(), l.gave_up), (0, false));
    }

    #[test]
    fn the_reset_count_outlives_the_connection() {
        use crate::drivers::lianli_aio::testing::{answering, connect_mock};
        let bus = MockBus::new();
        answering(&bus);
        let opens = Arc::default();
        let screen = || {
            let conn = connect_mock("test:reset_count", &bus, &opens).unwrap();
            LianLiHidLcd::with_connection(info(), conn, bus.clock())
        };
        let first = screen();
        first.conn.lcd_resets().store(MAX_RESETS, Ordering::SeqCst);
        drop(first);
        let again = screen();
        assert_eq!(opens.load(Ordering::SeqCst), 2, "a fresh connection");
        assert_eq!(again.resets(), MAX_RESETS);
    }

    #[test]
    fn after_a_wake_settings_and_picture_go_out_again() {
        use crate::drivers::lianli_aio::testing::{answering, connect_mock};
        let bus = MockBus::new();
        answering(&bus);
        let conn = connect_mock("test:screen_wake", &bus, &Arc::default()).unwrap();
        let mut l = LianLiHidLcd::with_connection(info(), conn, bus.clock());
        l.start().unwrap();
        l.show_frame(&Frame::solid(SIZE, SIZE, [1, 2, 3])).unwrap();
        let sent = |cmd: u8| {
            let w = bus.hid_writes();
            w.iter().filter(|w| w[..2] == [REPORT_B, cmd]).count()
        };
        let packets = sent(CMD_SEND_JPEG);
        bus.clear_events();
        l.keepalive().unwrap();
        assert_eq!((sent(CMD_LCD_CONTROL), sent(CMD_SEND_JPEG)), (0, 0));
        lianli_aio::woke_where(|k| k == "test:screen_wake");
        l.keepalive().unwrap();
        assert_eq!((sent(CMD_LCD_CONTROL), sent(CMD_SEND_JPEG)), (1, packets));
        // And once more when the AIO has had time to start.
        l.health_checked_at = Some(bus.clock().now() + Duration::from_secs(60));
        for _ in 0..30 {
            bus.clock().sleep(Duration::from_secs(1));
            l.keepalive().unwrap();
        }
        assert_eq!((sent(CMD_LCD_CONTROL), sent(CMD_SEND_JPEG)), (2, 2 * packets));
    }

    #[test]
    fn a_start_on_a_dead_connection_fails() {
        let bus = MockBus::new();
        let mut l = started(&bus);
        bus.fail_hid_writes(1, crate::transport::mock::Fail::Timeout);
        assert!(matches!(l.start(), Err(DeviceError::Timeout)));
        bus.clear_events();
        assert!(matches!(l.start(), Err(DeviceError::Disconnected)));
        assert!(l.show_frame(&Frame::solid(SIZE, SIZE, [1, 2, 3])).is_err());
        assert!(bus.hid_writes().is_empty(), "nothing on the dead handle");
    }

    #[test]
    fn a_screen_turned_off_at_stop_lights_up_when_it_starts_again() {
        let bus = MockBus::new();
        let mut l = started(&bus);
        l.set_option("on_stop", &serde_json::json!("Screen off")).unwrap();
        l.stop().unwrap();
        assert_eq!(&bus.hid_writes()[0][11..19], &lcd_control(MODE_SETTING, 0, 0, 24));
        // Paused and resumed, or started again after a crash: the same screen.
        bus.clear_events();
        l.start().unwrap();
        let w = bus.hid_writes();
        assert_eq!(w.len(), 1);
        assert_eq!(&w[0][11..19], &lcd_control(MODE_APPLICATION, 50, 0, 24));
        assert_eq!(l.mode(), Some(LcdMode::Live));
        l.set_brightness(70).unwrap();
        assert_eq!(&bus.hid_writes()[1][11..19], &lcd_control(MODE_SETTING, 70, 0, 24));
    }

    #[test]
    fn stop_returns_to_the_aio_screen() {
        let bus = MockBus::new();
        let mut l = started(&bus);
        l.stop().unwrap();
        let w = bus.hid_writes();
        assert_eq!(w.len(), 1);
        assert_eq!(&w[0][11..19], &lcd_control(MODE_LOCAL_UI, 50, 0, 24));
        assert!(l.show_frame(&Frame::solid(SIZE, SIZE, [0, 0, 0])).is_err());
        let bus = MockBus::new();
        let mut l = started(&bus);
        l.set_option("on_stop", &serde_json::json!("Keep last frame")).unwrap();
        l.stop().unwrap();
        assert!(bus.hid_writes().is_empty());
    }
}
