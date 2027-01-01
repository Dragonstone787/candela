//! Lian Li screens on raw USB (VID `0x1CBE`, WinUSB on Windows): the HydroShift II
//! LCD Circle (`a021`, round 480×480) and Square (`a034`, 480×480), the HydroShift II
//! OLED Curve (`a068`, 1080×2288 OLED), the Lancool 207 Digital (`a065`, 720×1472),
//! the Universal Screen 8.8" (`a088`, 480×1920), the Vision 9.2" (`a092`, 464×1920),
//! the TL Flex LCD (`a018`) and SL Infinity Flex LCD (`a019`, 400×400), and the
//! screens of the UNI FAN SL V3 (`0005`) and TL V2 (`0006`) wireless LCD fans
//! (400×400).
//!
//! **Experimental**, untested on real hardware. Ported from lian-li-linux
//! (<https://github.com/sgtaziz/lian-li-linux>, commit 09b7ffecc8; Copyright (c) 2026
//! sgtaziz, MIT licence, see the NOTICE file of this crate):
//! `crates/lianli-devices/src/winusb/lcd/` (`core.rs`, `base.rs`, `slv3.rs`,
//! `h2_lcd.rs`, `hs2_oled.rs`, `mod.rs`), `crates/lianli-devices/src/slv3_lcd.rs`,
//! `crates/lianli-shared/src/screen.rs` and the names and ids of
//! `crates/lianli-shared/src/device_id.rs`. The start-up sequences, timeouts, buffer
//! back-pressure and recovery follow theirs step by step, because this firmware is
//! fragile: a write cut short by a timeout desynchronises it and only a power cycle
//! brings it back.
//!
//! Protocol: interface 0, bulk OUT `0x01`, bulk IN `0x81`. Every command is a 512-byte
//! DES-CBC header (see [`super::lianli_crypto`]) followed by its payload in the same
//! transfer, then one reply of up to 512 bytes is read and the pipe is drained. Byte 8
//! of a frame reply is the panel's buffer level; above 3 the driver polls `QueryBlock`
//! until it drops to 2; a panel still busy after 30 s is an error. Frames are JPEG
//! (`0x65`), except on the OLED Curve, which takes PNG (`0x66`) of at most 1 MiB: a
//! detailed picture is simplified until it fits ([`PngFitEncoder`]). A failed write is
//! retried once after closing and reopening the USB handle (never a port reset, never
//! resuming a partial packet). A HydroShift II LCD that leaves [`SILENT_REOPEN`] frames
//! in a row unanswered gets a fresh handle and the start-up again; still silent at
//! [`SILENT_GIVE_UP`], it is given up and opened afresh.
//!
//! Start-up, by model, as lian-li-linux does it:
//! - HydroShift II LCD: StopPlay, GetVer, frame rate 30, SyncClock, StopClock. Before
//!   the first frame a transparent PNG (which pauses the AIO's coolant display) and a
//!   black JPEG clear the two layers, so a panel Candela never draws on keeps its own
//!   display.
//! - OLED Curve: GetVer, WarnSwitch off, StopPlay, frames hidden, SyncClock, StopClock
//!   until acknowledged, both layers cleared, GetH264Block.
//! - Lancool 207 Digital: StopPlay, GetVer, SyncClock, StopClock, both layers cleared.
//! - Universal Screen and Vision 9.2": StopPlay, GetVer, frame rate 120, GetH264Block,
//!   SyncClock, StopClock, both layers cleared.
//! - TL Flex and SL Infinity Flex LCD: GetVer, then their three layers reset back to
//!   back before any reply is read (a transparent PNG, a black JPEG, a transparent
//!   360×360 PNG on the third layer): their firmware stops answering after its first
//!   frame otherwise. They take no StopPlay.
//! - The LCD fans use the older header form: frame rate 120 and GetVer. Each frame is
//!   one 102,400-byte transfer (header, JPEG, zeros), and the brightness follows the
//!   firmware's curve (0, 25, 50, 75 and 100 % become 0, 10, 30, 40 and 100).
//!
//! The HydroShift II LCD's pump and fans share its USB interface; they are
//! [`super::lianli_h2_aio`], on the same connection ([`super::lianli_usb_link`]). While
//! the screen streams, their command waits on the connection for room in the panel's
//! buffer, as lian-li-linux's rule allows it: the screen sends it before a frame (at
//! the level the last frame left, which only drops until the next one) and after a
//! frame (at the level its reply brings). One the rule has held back 3 s, the 3.6 s
//! since the last one being over, gets a window before the next frame: the screen
//! polls QueryBlock for at most a second until the buffer is down to 1, then sends it
//! if the rule allows. Every packet passes the connection's allow-list right before it
//! is written.

use super::SupportedLcd;
use super::lianli_crypto::{CMD_GET_VER, PacketBuilder};
use super::lianli_usb_link::{
    self, Allow, CONTROL_SAFE_LEVEL, EP_IN, EP_OUT, FAN_LCD_TRANSFER, Kind, Link, REPLY_LEN,
    buffer_level,
};
use crate::clock::{Clock, SystemClock, utc_civil};
use crate::device::{
    FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
use crate::encode::{
    JpegEncoder, JpegSettings, PngFitEncoder, Subsampling, encode_jpeg, encode_png_rgba,
};
use crate::frame::{Fit, Frame};
use crate::transport::usb::NusbBulk;
use crate::transport::{BulkIo, stable_tail};
use candela_core::{DeviceError, DeviceOption, DeviceResult, OptionKind};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "lianli_usb_lcd";

const HOLDERS: &str = "L-Connect 3 or lian-li-linux may hold the device; quit it and retry";

const fn entry(pid: u16, name: &'static str) -> SupportedLcd {
    SupportedLcd {
        driver: DRIVER,
        vendor: "Lian Li",
        name,
        vid: 0x1CBE,
        pid,
        hid_interface: None,
        usb_bulk: true,
        experimental: true,
    }
}

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedLcd] = &[
    entry(0xA021, "HydroShift II LCD Circle"),
    entry(0xA034, "HydroShift II LCD Square"),
    entry(0xA068, "HydroShift II OLED Curve"),
    entry(0xA065, "Lancool 207 Digital"),
    entry(0xA088, "Universal Screen 8.8\""),
    entry(0xA092, "Vision 9.2\""),
    entry(0xA018, "TL Flex LCD"),
    entry(0xA019, "SL Infinity Flex LCD"),
    entry(0x0005, "UNI FAN SL V3 Wireless LCD"),
    entry(0x0006, "UNI FAN TL V2 Wireless LCD"),
];

/// Pause after StopPlay.
const WAKE_STEP: Duration = Duration::from_millis(150);
const BUFFER_POLL: Duration = Duration::from_millis(50);
const BUFFER_POLL_CAP: u32 = 600;
const BUFFER_WAIT_MAX: Duration = Duration::from_secs(30);
/// Reply byte 8 above this means the panel is busy.
const BUFFER_HIGH: u8 = 3;
const BUFFER_RESUME: u8 = 2;
const STOP_CLOCK_POLLS: u32 = 40;
const STOP_CLOCK_POLL_GAP: Duration = Duration::from_millis(50);
/// After this many failed recoveries in a row the device is given up.
const MAX_RECOVERIES: u32 = 5;
/// HydroShift II: frames and QueryBlocks in a row without a reply until the handle is
/// reopened, and until the device is given up.
const SILENT_REOPEN: u32 = 3;
const SILENT_GIVE_UP: u32 = 6;
/// HydroShift II: how long the screen holds a frame back, at most, for a pump and fan
/// command the buffer rule has kept waiting too long.
const COOLING_WINDOW: Duration = Duration::from_secs(1);
/// The Flex LCDs' third layer: a square this big.
const FLEX_LAYER3: u32 = 360;

/// Per-model parameters (lian-li-linux `ScreenInfo` and the variant modules).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Model {
    /// The start-up sequence and the commands the allow-list takes.
    pub kind: Kind,
    pub width: u32,
    pub height: u32,
    pub shape: LcdShape,
    /// Frames are PNG (OLED overlay layer) instead of JPEG.
    pub png: bool,
    pub jpeg_quality: u8,
    pub max_payload: usize,
    pub write_timeout: Duration,
    pub read_timeout: Duration,
    pub max_fps: f32,
    pub default_fps: f32,
}

impl Model {
    /// What the model's connection may carry.
    pub fn allow(&self) -> Allow {
        Allow {
            kind: self.kind,
            max_payload: self.max_payload,
        }
    }
}

const H2_LCD: Model = Model {
    kind: Kind::H2Lcd { square: true },
    width: 480,
    height: 480,
    shape: LcdShape::Rectangle,
    png: false,
    jpeg_quality: 85,
    max_payload: 153_600,
    // Short write timeouts cut packets mid-transfer and wedge the panel.
    write_timeout: Duration::from_millis(2_000),
    read_timeout: Duration::from_millis(2_000),
    max_fps: 30.0,
    default_fps: 10.0,
};

const OLED_CURVE: Model = Model {
    kind: Kind::OledCurve,
    width: 1080,
    height: 2288,
    shape: LcdShape::Rectangle,
    png: true,
    jpeg_quality: 95,
    max_payload: 1_048_576,
    write_timeout: Duration::from_millis(2_000),
    read_timeout: Duration::from_millis(200),
    max_fps: 10.0,
    default_fps: 4.0,
};

const LANCOOL_207: Model = Model {
    kind: Kind::Lancool207,
    width: 720,
    height: 1472,
    shape: LcdShape::Rectangle,
    png: false,
    jpeg_quality: 95,
    max_payload: 512_000,
    write_timeout: Duration::from_millis(2_000),
    read_timeout: Duration::from_millis(200),
    max_fps: 30.0,
    default_fps: 10.0,
};

/// The Universal Screen 8.8"; the Vision 9.2" is 464 wide.
const BAR: Model = Model {
    kind: Kind::Bar,
    width: 480,
    height: 1920,
    shape: LcdShape::Rectangle,
    png: false,
    jpeg_quality: 95,
    max_payload: 512_000,
    write_timeout: Duration::from_millis(2_000),
    read_timeout: Duration::from_millis(2_000),
    max_fps: 30.0,
    default_fps: 10.0,
};

const FLEX: Model = Model {
    kind: Kind::Flex,
    width: 400,
    height: 400,
    ..BAR
};

const FAN_LCD: Model = Model {
    kind: Kind::FanLcd,
    width: 400,
    height: 400,
    shape: LcdShape::Rectangle,
    png: false,
    jpeg_quality: 90,
    // The header and the picture share the fixed transfer.
    max_payload: FAN_LCD_TRANSFER - 512,
    write_timeout: Duration::from_millis(200),
    read_timeout: Duration::from_millis(5_000),
    max_fps: 30.0,
    default_fps: 10.0,
};

/// The model for a product id.
pub fn model_for(pid: u16) -> Option<Model> {
    match pid {
        0xA021 => Some(Model {
            kind: Kind::H2Lcd { square: false },
            shape: LcdShape::Round,
            ..H2_LCD
        }),
        0xA034 => Some(H2_LCD),
        0xA068 => Some(OLED_CURVE),
        0xA065 => Some(LANCOOL_207),
        0xA088 => Some(BAR),
        0xA092 => Some(Model { width: 464, ..BAR }),
        0xA018 | 0xA019 => Some(FLEX),
        0x0005 | 0x0006 => Some(FAN_LCD),
        _ => None,
    }
}

/// The LCD fans' brightness curve (lian-li-linux's `slv3_brightness_lut`): 0, 25, 50,
/// 75 and 100 % become 0, 10, 30, 40 and 100, on straight lines between.
fn fan_lcd_brightness(percent: u8) -> u8 {
    const ANCHORS: [(u8, u8); 5] = [(0, 0), (25, 10), (50, 30), (75, 40), (100, 100)];
    let v = percent.min(100);
    let hi = ANCHORS
        .iter()
        .position(|&(at, _)| at >= v)
        .unwrap_or(ANCHORS.len() - 1);
    let (hi_in, hi_out) = ANCHORS[hi];
    if hi == 0 || hi_in == v {
        return hi_out;
    }
    let (lo_in, lo_out) = ANCHORS[hi - 1];
    let span = u32::from(hi_in - lo_in);
    let step = u32::from(hi_out - lo_out);
    lo_out + ((u32::from(v - lo_in) * step + span / 2) / span) as u8
}

fn now_utc() -> (u16, u8, u8, u8, u8, u8) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    utc_civil(secs)
}

/// A transparent PNG of `width`×`height`.
fn transparent_png(width: u32, height: u32) -> Vec<u8> {
    let rgba = vec![0; width as usize * height as usize * 4];
    let frame = Frame::from_rgba(width, height, rgba).expect("size matches");
    encode_png_rgba(&frame, 6)
}

fn framed(mut header: Vec<u8>, payload: &[u8]) -> Vec<u8> {
    header.extend_from_slice(payload);
    header
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OnStop {
    KeepFrame,
    Off,
}

/// An open Lian Li USB screen.
pub struct LianLiUsbLcd {
    info: LcdInfo,
    model: Model,
    link: Arc<Link>,
    clock: Arc<dyn Clock>,
    builder: PacketBuilder,
    jpeg: JpegEncoder,
    png: PngFitEncoder,
    initialized: bool,
    layers_cleared: bool,
    playback_stopped: bool,
    /// The handle was reopened because the panel stopped answering, and it hasn't
    /// answered since.
    silent_reopened: bool,
    failures: u32,
    gone: bool,
    brightness: u8,
    rotation: u16,
    on_stop: OnStop,
    mode: Option<LcdMode>,
}

impl LianLiUsbLcd {
    /// A screen on a connection of its own.
    pub fn new(info: LcdInfo, model: Model, bulk: Box<dyn BulkIo>, clock: Arc<dyn Clock>) -> Self {
        let link = Link::private(&info.name, model.allow(), bulk, clock.clone());
        Self::on_link(info, model, link, clock)
    }

    /// A screen on a connection it may share with the HydroShift II's control.
    pub(crate) fn on_link(
        info: LcdInfo,
        model: Model,
        link: Arc<Link>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            builder: PacketBuilder::new(clock.clone()),
            jpeg: JpegEncoder::new(JpegSettings {
                quality: model.jpeg_quality,
                subsampling: Subsampling::S420,
                jfif_component_ids: true,
                max_bytes: Some(model.max_payload),
            }),
            png: PngFitEncoder::new(model.max_payload),
            info,
            model,
            link,
            clock,
            initialized: false,
            layers_cleared: false,
            playback_stopped: false,
            silent_reopened: false,
            failures: 0,
            gone: false,
            brightness: 100,
            rotation: 0,
            on_stop: OnStop::KeepFrame,
            mode: None,
        }
    }

    /// The LCD fans take the older header form.
    fn legacy(&self) -> bool {
        self.model.kind == Kind::FanLcd
    }

    /// Writes a packet, reads its reply and drains the pipe, holding the connection
    /// throughout so the HydroShift II's control can't take the reply. The outer error
    /// is the write's; the inner result is the reply.
    fn transact(&mut self, packet: &[u8]) -> DeviceResult<DeviceResult<Vec<u8>>> {
        let link = self.link.clone();
        let mut io = link.lock();
        io.write(packet, self.model.write_timeout)?;
        let mut buf = [0u8; REPLY_LEN];
        let read = io
            .read(&mut buf, self.model.read_timeout)
            .map(|n| buf[..n].to_vec());
        io.read_flush();
        Ok(read)
    }

    /// Like [`Self::transact`], with a missing reply as `Ok(None)`.
    fn exchange(&mut self, packet: &[u8], label: &str) -> DeviceResult<Option<Vec<u8>>> {
        Ok(match self.transact(packet)? {
            Ok(r) if !r.is_empty() => Some(r),
            Ok(_) | Err(DeviceError::Timeout) => {
                tracing::debug!("{}: no reply to {label}", self.info.name);
                None
            }
            Err(e) => {
                tracing::warn!("{}: reading the reply to {label}: {e}", self.info.name);
                None
            }
        })
    }

    /// Ends the connection for everyone sharing it: the device went away or stopped
    /// answering.
    fn give_up(&mut self) -> DeviceError {
        self.gone = true;
        self.link.mark_gone();
        DeviceError::Disconnected
    }

    /// Closes and reopens the USB handle (the vendor's ReInitDev); falls back to
    /// clearing endpoint halts. Gives up after repeated failures.
    fn try_recover(&mut self) -> DeviceResult<()> {
        if self.gone || self.link.is_gone() {
            return Err(self.give_up());
        }
        self.failures += 1;
        let link = self.link.clone();
        let mut io = link.lock();
        match io.reopen() {
            Ok(()) => {
                self.failures = 0;
                link.disarm();
                tracing::debug!("{}: recovered by reopening the handle", self.info.name);
                return Ok(());
            }
            Err(DeviceError::Disconnected) => {
                drop(io);
                return Err(self.give_up());
            }
            Err(e) => tracing::warn!("{}: reopen failed: {e}", self.info.name),
        }
        let out_ok = io.clear_halt(EP_OUT).is_ok();
        let _ = io.clear_halt(EP_IN);
        drop(io);
        if out_ok && self.failures <= MAX_RECOVERIES {
            return Ok(());
        }
        Err(self.give_up())
    }

    /// A control command: on a write failure, recover once and retry. Failures are
    /// logged, not returned (as the vendor tool does).
    fn send_command(&mut self, header: Vec<u8>, label: &str) {
        if let Err(e) = self.exchange(&header, label) {
            tracing::warn!("{}: {label} failed: {e}", self.info.name);
            if let Err(r) = self.try_recover() {
                tracing::warn!("{}: {label} recovery skipped: {r}", self.info.name);
                return;
            }
            if let Err(e2) = self.exchange(&header, label) {
                tracing::warn!("{}: {label} retry failed: {e2}", self.info.name);
                return;
            }
        }
        self.failures = 0;
    }

    /// Stops the firmware's own playback, once per start, on the models that take StopPlay.
    fn stop_playback(&mut self) -> DeviceResult<()> {
        if self.playback_stopped || !self.model.kind.stop_play() {
            self.playback_stopped = true;
            return Ok(());
        }
        let header = self.builder.stop_play();
        let _ = self.transact(&header)?;
        self.clock.sleep(WAKE_STEP);
        self.playback_stopped = true;
        Ok(())
    }

    fn read_firmware(&mut self) {
        let header = if self.legacy() {
            self.builder.legacy_get_ver()
        } else {
            self.builder.get_ver()
        };
        match self.exchange(&header, "GetVer") {
            Ok(Some(r)) => {
                self.failures = 0;
                // The LCD fans' answer counts only if it is GetVer's.
                if self.legacy() && r.first() != Some(&CMD_GET_VER) {
                    return;
                }
                let bytes = r.get(8..40.min(r.len())).unwrap_or_default();
                let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
                let fw = String::from_utf8_lossy(&bytes[..end]).trim().to_string();
                if !fw.is_empty() {
                    tracing::info!("{}: firmware {fw}", self.info.name);
                    self.info.firmware = Some(fw);
                }
            }
            Ok(None) => {}
            Err(e) => tracing::warn!("{}: GetVer failed: {e}", self.info.name),
        }
    }

    fn set_frame_rate(&mut self, fps: u8) -> DeviceResult<()> {
        let header = if self.legacy() {
            self.builder.legacy_frame_rate(fps)
        } else {
            self.builder.frame_rate(fps)
        };
        self.exchange(&header, "frame rate").map(|_| ())
    }

    /// SyncClock in the mode lian-li-linux uses (2), then StopClock.
    fn sync_and_stop_clock(&mut self) {
        let sync = self.builder.sync_clock(now_utc(), 2);
        self.send_command(sync, "SyncClock");
        let stop_clock = self.builder.stop_clock();
        self.send_command(stop_clock, "StopClock");
    }

    /// Asks the H.264 block size: part of the start-up, though Candela sends no H.264.
    fn query_h264_block(&mut self) {
        let block = self.builder.get_h264_block();
        if let Err(e) = self.transact(&block) {
            tracing::debug!("{}: GetH264Block failed: {e}", self.info.name);
        }
    }

    /// Forgets earlier failures and drains stale replies.
    fn reset_failure_state(&mut self) {
        self.failures = 0;
        self.gone = false;
        self.link.lock().read_flush();
    }

    /// HydroShift II LCD: StopPlay, GetVer, frame rate 30, SyncClock, StopClock. The
    /// layers are cleared before the first frame.
    fn h2_init(&mut self) {
        self.layers_cleared = false;
        self.reset_failure_state();
        if let Err(e) = self.stop_playback() {
            tracing::warn!("{}: stopping playback failed: {e}", self.info.name);
        }
        self.read_firmware();
        if let Err(e) = self.set_frame_rate(30) {
            tracing::warn!("{}: frame rate failed, continuing: {e}", self.info.name);
        }
        self.sync_and_stop_clock();
    }

    /// OLED Curve: GetVer, WarnSwitch off, StopPlay, hide frames, SyncClock, StopClock
    /// until acknowledged, clear both layers, query the H.264 block size.
    fn oled_init(&mut self) -> DeviceResult<()> {
        self.reset_failure_state();
        self.read_firmware();
        let warn = self.builder.warn_switch(false);
        self.send_command(warn, "WarnSwitch");
        self.stop_playback()?;
        let hide = self.builder.hide_show_frames_none();
        self.send_command(hide, "SetHideShowFramesNone");
        let sync = self.builder.sync_clock(now_utc(), 2);
        self.send_command(sync, "SyncClock");
        for _ in 0..STOP_CLOCK_POLLS {
            let header = self.builder.stop_clock();
            match self.exchange(&header, "StopClock") {
                Ok(Some(r)) if r.len() > 9 && r[8] == 0xFF && r[9] == 0xFF => break,
                Ok(Some(_)) => self.clock.sleep(STOP_CLOCK_POLL_GAP),
                Ok(None) => break,
                Err(e) => {
                    tracing::warn!("{}: StopClock failed: {e}", self.info.name);
                    break;
                }
            }
        }
        for _ in 0..2 {
            let clear = self.builder.clear_png();
            self.send_command(clear, "ClearPng");
        }
        self.clear_jpeg_layer();
        self.query_h264_block();
        Ok(())
    }

    /// Lancool 207 Digital: StopPlay, GetVer, SyncClock, StopClock, both layers cleared.
    fn base_init(&mut self) -> DeviceResult<()> {
        self.reset_failure_state();
        self.stop_playback()?;
        self.read_firmware();
        self.sync_and_stop_clock();
        self.clear_layers();
        Ok(())
    }

    /// Universal Screen and Vision 9.2": StopPlay, GetVer, frame rate 120,
    /// GetH264Block, SyncClock, StopClock, both layers cleared.
    fn bar_init(&mut self) -> DeviceResult<()> {
        self.reset_failure_state();
        self.stop_playback()?;
        self.read_firmware();
        self.set_frame_rate(120)?;
        self.query_h264_block();
        self.sync_and_stop_clock();
        self.clear_layers();
        Ok(())
    }

    /// TL Flex and SL Infinity Flex LCD: GetVer, then the three layers reset back to
    /// back; only the first two are acknowledged.
    fn flex_init(&mut self) -> DeviceResult<()> {
        self.reset_failure_state();
        self.read_firmware();
        let png = transparent_png(self.model.width, self.model.height);
        let jpeg = self.black_jpeg()?;
        let layer3 = transparent_png(FLEX_LAYER3, FLEX_LAYER3);
        let packets = [
            framed(self.builder.push_png(png.len()), &png),
            framed(self.builder.push_jpg(jpeg.len()), &jpeg),
            framed(self.builder.flex_layer(layer3.len(), 0, 0), &layer3),
        ];
        let link = self.link.clone();
        let mut io = link.lock();
        for packet in &packets {
            io.write(packet, self.model.write_timeout)?;
        }
        let mut reply = [0u8; REPLY_LEN];
        for _ in 0..2 {
            if let Err(e) = io.read(&mut reply, self.model.read_timeout) {
                tracing::debug!("{}: no reply to a layer reset: {e}", self.info.name);
                break;
            }
        }
        io.read_flush();
        self.failures = 0;
        Ok(())
    }

    /// The LCD fans: frame rate 120 and GetVer, in the older header form.
    fn fan_init(&mut self) -> DeviceResult<()> {
        self.reset_failure_state();
        self.set_frame_rate(120)?;
        self.read_firmware();
        Ok(())
    }

    fn initialize(&mut self) -> DeviceResult<()> {
        // Only the HydroShift II LCD clears its layers later, before its first frame.
        self.layers_cleared = true;
        self.playback_stopped = false;
        let replies = self.link.lock().replies();
        match self.model.kind {
            Kind::H2Lcd { .. } => self.h2_init(),
            Kind::OledCurve => self.oled_init()?,
            Kind::Lancool207 => self.base_init()?,
            Kind::Bar => self.bar_init()?,
            Kind::Flex => self.flex_init()?,
            Kind::FanLcd => self.fan_init()?,
        }
        self.initialized = true;
        // Without it the HydroShift II's control sends its own wake-up.
        if self.playback_stopped && self.link.lock().replies() > replies {
            self.link.set_armed();
        }
        Ok(())
    }

    /// HydroShift II: a panel that stopped answering gets a fresh handle and the
    /// start-up again, then is given up.
    fn check_silence(&mut self) -> DeviceResult<()> {
        if !matches!(self.model.kind, Kind::H2Lcd { .. }) {
            return Ok(());
        }
        let unanswered = self.link.lock().unanswered();
        if unanswered < SILENT_REOPEN {
            self.silent_reopened = false;
            return Ok(());
        }
        if unanswered >= SILENT_GIVE_UP {
            tracing::warn!("{}: the panel doesn't answer any more", self.info.name);
            return Err(self.give_up());
        }
        if !self.silent_reopened {
            tracing::warn!("{}: no reply to {unanswered} frames, reopening", self.info.name);
            self.silent_reopened = true;
            self.try_recover()?;
            self.initialize()?;
        }
        Err(DeviceError::Timeout)
    }

    /// Before anything goes out: a connection the device went away from ends the
    /// screen too.
    fn check_link(&mut self) -> DeviceResult<()> {
        if self.link.is_gone() {
            return Err(self.give_up());
        }
        Ok(())
    }

    fn black_jpeg(&self) -> DeviceResult<Vec<u8>> {
        let black = Frame::solid(self.model.width, self.model.height, [0, 0, 0]);
        encode_jpeg(&black, self.model.jpeg_quality, Subsampling::S420, true)
    }

    fn clear_jpeg_layer(&mut self) {
        match self.black_jpeg() {
            Ok(jpg) => {
                let packet = framed(self.builder.push_jpg(jpg.len()), &jpg);
                if let Err(e) = self.exchange(&packet, "ClearJpgLayer") {
                    tracing::warn!("{}: clearing the JPEG layer failed: {e}", self.info.name);
                }
            }
            Err(e) => tracing::warn!("{}: blank JPEG: {e}", self.info.name),
        }
    }

    /// A transparent PNG (on the HydroShift II it pauses the firmware's coolant
    /// overlay), then a black JPEG clears the background. Returns whether the PNG
    /// reached the panel.
    fn clear_layers(&mut self) -> bool {
        let png = transparent_png(self.model.width, self.model.height);
        let packet = framed(self.builder.push_png(png.len()), &png);
        let png_sent = match self.exchange(&packet, "ClearPngLayer") {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!("{}: clearing the PNG layer failed: {e}", self.info.name);
                false
            }
        };
        self.clear_jpeg_layer();
        png_sent
    }

    fn query_buffer_level(&mut self) -> Option<u8> {
        let header = self.builder.query_block();
        match self.transact(&header).ok()? {
            Ok(r) => buffer_level(&r),
            Err(_) => None,
        }
    }

    /// Polls QueryBlock every 50 ms until the buffer level is at most `threshold`.
    /// A panel still busy after 30 s (or 600 polls) is an error. One that stops
    /// answering the query is not: the frame went out, and the next one finds out.
    fn wait_buffer(&mut self, threshold: u8) -> DeviceResult<()> {
        let deadline = self.clock.now() + BUFFER_WAIT_MAX;
        let mut last = None;
        for _ in 0..BUFFER_POLL_CAP {
            if self.clock.now() >= deadline {
                break;
            }
            match self.query_buffer_level() {
                Some(level) if level <= threshold => return Ok(()),
                Some(level) => {
                    last = Some(level);
                    self.clock.sleep(BUFFER_POLL);
                }
                None => return Ok(()),
            }
        }
        tracing::warn!("{}: the panel stayed busy (buffer level {last:?})", self.info.name);
        Err(DeviceError::Timeout)
    }

    /// HydroShift II: sends the pump and fan command the connection holds, if the
    /// buffer rule lets it go out now ([`super::lianli_usb_link`]). A failure is only
    /// logged: it isn't the frame's.
    fn flush_cooling(&mut self) {
        let link = self.link.clone();
        let mut io = link.lock();
        if let Err(e) = io.flush_cooling() {
            tracing::warn!("{}: the pump and fan command failed: {e}", self.info.name);
        }
    }

    /// Before a frame, on the HydroShift II: the pump and fan command the connection
    /// holds goes out if the rule allows it at the level the last frame left (it only
    /// drops until the next frame). One the rule has held back too long
    /// ([`super::lianli_usb_link::LinkIo::cooling_overdue`]) gets a window: QueryBlock
    /// every 50 ms, for at most [`COOLING_WINDOW`], until the buffer is down to 1, and
    /// it goes out if the rule allows it then.
    fn cooling_window(&mut self) {
        self.flush_cooling();
        if !self.link.lock().cooling_overdue() {
            return;
        }
        let deadline = self.clock.now() + COOLING_WINDOW;
        while let Some(level) = self.query_buffer_level() {
            if level <= CONTROL_SAFE_LEVEL || self.clock.now() >= deadline {
                break;
            }
            self.clock.sleep(BUFFER_POLL);
        }
        self.flush_cooling();
    }

    /// The header and picture in one transfer; on the LCD fans, zeros fill the
    /// transfer up to its fixed length.
    fn frame_packet(&mut self, data: &[u8]) -> Vec<u8> {
        let header = if self.legacy() {
            self.builder.legacy_push_jpg(data.len())
        } else if self.model.png {
            self.builder.push_png(data.len())
        } else {
            self.builder.push_jpg(data.len())
        };
        let mut packet = framed(header, data);
        if self.legacy() {
            packet.resize(FAN_LCD_TRANSFER, 0);
        }
        packet
    }

    /// Sends one encoded frame (JPEG or PNG) with back-pressure and one recovery, and
    /// on the HydroShift II lets the pump and fan command through before and after it.
    fn send_encoded(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.stop_playback()?;
        if data.len() > self.model.max_payload {
            return Err(DeviceError::Protocol(format!(
                "frame of {} bytes exceeds the panel's {}-byte limit",
                data.len(),
                self.model.max_payload
            )));
        }
        self.cooling_window();
        let packet = self.frame_packet(data);
        let reply = match self.exchange(&packet, "frame") {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("{}: frame write failed: {e}", self.info.name);
                self.try_recover()?;
                self.exchange(&packet, "frame")?
            }
        };
        self.failures = 0;
        self.check_silence()?;
        // The LCD fans report no buffer level.
        if !self.legacy()
            && reply
                .as_deref()
                .and_then(buffer_level)
                .is_some_and(|l| l > BUFFER_HIGH)
        {
            self.wait_buffer(BUFFER_RESUME)?;
        }
        self.flush_cooling();
        Ok(())
    }

    fn encode(&mut self, frame: &Frame) -> DeviceResult<Vec<u8>> {
        let (w, h) = (self.model.width, self.model.height);
        let fitted;
        let mut f = frame;
        if f.width() != w || f.height() != h {
            fitted = f.resized(w, h, Fit::Cover);
            f = &fitted;
        }
        let rotated;
        if self.rotation != 0 {
            rotated = f.rotated(self.rotation);
            f = &rotated;
        }
        if self.model.png {
            let was_lossless = self.png.lossless();
            let png = self.png.encode(f)?;
            if was_lossless && !self.png.lossless() {
                tracing::info!(
                    "{}: a detailed picture is sent simplified to fit the panel's {}-byte limit",
                    self.info.name,
                    self.model.max_payload
                );
            }
            return Ok(png);
        }
        self.jpeg.encode(f)
    }

    fn send_brightness(&mut self, level: u8) -> DeviceResult<()> {
        self.check_link()?;
        let header = if self.legacy() {
            self.builder.legacy_brightness(fan_lcd_brightness(level))
        } else {
            self.builder.brightness(level)
        };
        self.exchange(&header, "brightness").map(|_| ())
    }
}

impl LcdDevice for LianLiUsbLcd {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn oled(&self) -> bool {
        self.model.kind == Kind::OledCurve
    }

    fn capabilities(&self) -> LcdCapabilities {
        let mut notes = vec!["Experimental: not yet tested on real hardware.".to_string()];
        match self.model.kind {
            Kind::OledCurve => {
                notes.push(
                    "Frames are sent as PNG, which costs more CPU than JPEG: keep the rate low."
                        .into(),
                );
                notes.push(
                    "The screen takes at most 1 MiB per frame: a photo background is sent at \
                     half resolution (in 2×2 pixel blocks) so it fits."
                        .into(),
                );
            }
            Kind::H2Lcd { .. } => {
                notes.push(
                    "The pump and fans share this USB connection; Candela shows them as a \
                     separate device. Don't run L-Connect 3 or lian-li-linux at the same time."
                        .into(),
                );
                notes.push(
                    "While Candela sets the pump or fans, their command waits for room in the \
                     screen's buffer: now and then the screen holds a frame back for up to a \
                     second to let it through."
                        .into(),
                );
                notes.push(
                    "The AIO's own coolant display returns only after a power cycle once \
                     Candela has drawn on the screen."
                        .into(),
                );
            }
            Kind::Flex => notes.push(
                "The fans and lighting of the Flex LCD are on Lian Li's Flex controller, a \
                 separate device."
                    .into(),
            ),
            Kind::FanLcd => notes.push(
                "lian-li-linux first switches these fans to video mode over the L-Wireless \
                 transmitter; Candela doesn't yet, so the screen may keep showing its own \
                 picture."
                    .into(),
            ),
            Kind::Lancool207 | Kind::Bar => notes.push(
                "Don't run L-Connect 3 or lian-li-linux at the same time.".into(),
            ),
        }
        LcdCapabilities {
            live: Some(LiveCaps {
                max_fps: self.model.max_fps,
                default_fps: self.model.default_fps,
                format: if self.model.png {
                    FrameFormat::Png
                } else {
                    FrameFormat::Jpeg
                },
            }),
            can_turn_off: true,
            brightness: true,
            notes,
            ..Default::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.check_link()?;
        self.initialize()?;
        // Sends the brightness: the panel may still be dark from "Screen off" when
        // Candela last stopped.
        self.set_mode(&LcdMode::Live)
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        if self.gone {
            return Err(DeviceError::Disconnected);
        }
        self.check_link()?;
        if !self.initialized {
            self.initialize()?;
        }
        if !self.layers_cleared {
            self.layers_cleared = self.clear_layers();
        }
        if self.mode == Some(LcdMode::Off) {
            self.set_mode(&LcdMode::Live)?;
        }
        let data = self.encode(frame)?;
        self.send_encoded(&data)
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        self.brightness = percent.min(100);
        if self.mode == Some(LcdMode::Off) {
            return Ok(());
        }
        self.send_brightness(self.brightness)
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        let level = match mode {
            LcdMode::Live => self.brightness,
            LcdMode::Off => 0,
            other => return Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        };
        self.send_brightness(level)?;
        self.mode = Some(mode.clone());
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut v = vec![DeviceOption {
            key: "on_stop".into(),
            label: "When Candela stops".into(),
            help: "Keep the last frame, or turn the screen dark.".into(),
            kind: OptionKind::Choice {
                options: vec!["Keep last frame".into(), "Screen off".into()],
            },
            value: match self.on_stop {
                OnStop::KeepFrame => "Keep last frame",
                OnStop::Off => "Screen off",
            }
            .into(),
            default: "Keep last frame".into(),
            group: None,
            on_device: false,
            for_now: false,
        }];
        if self.model.width == self.model.height {
            v.push(DeviceOption {
                key: "rotation".into(),
                label: "Rotation".into(),
                help: "Rotates the picture (degrees clockwise).".into(),
                kind: OptionKind::Choice {
                    options: ["0", "90", "180", "270"].map(String::from).to_vec(),
                },
                value: self.rotation.to_string().into(),
                default: "0".into(),
                group: None,
                on_device: false,
                for_now: false,
            });
        }
        v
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
            "on_stop" => {
                self.on_stop = if s == "Screen off" {
                    OnStop::Off
                } else {
                    OnStop::KeepFrame
                }
            }
            "rotation" => self.rotation = s.parse().unwrap_or(0),
            _ => unreachable!("checked above"),
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        if self.gone || !self.initialized || self.link.is_gone() {
            return Ok(());
        }
        let r = self.stop_playback();
        if self.on_stop == OnStop::Off {
            self.set_mode(&LcdMode::Off)?;
        }
        r
    }
}

/// Opens a matched USB device, or joins the connection the HydroShift II's pump and
/// fan control already holds.
pub fn open(
    dev: nusb::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let model = model_for(entry.pid)
        .ok_or_else(|| DeviceError::Unsupported(format!("product {:04x}", entry.pid)))?;
    let serial = dev.serial_number().map(str::to_string);
    let location = crate::transport::usb::location(&dev);
    let key = lianli_usb_link::device_key(entry.vid, entry.pid, &location);
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let link = lianli_usb_link::connect(&key, entry.name, model.allow(), clock.clone(), || {
        let bulk = NusbBulk::open(dev, 0, true, &[EP_OUT, EP_IN], HOLDERS)?;
        Ok(Box::new(bulk) as Box<dyn BulkIo>)
    })?;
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
        width: model.width,
        height: model.height,
        shape: model.shape,
    };
    Ok(Box::new(LianLiUsbLcd::on_link(info, model, link, clock)))
}

#[cfg(test)]
mod tests {
    use super::super::lianli_crypto::{
        CMD_BRIGHTNESS, CMD_CLEAR_PNG, CMD_FRAME_RATE, CMD_GET_H264_BLOCK, CMD_HIDE_SHOW_FRAMES,
        CMD_PUSH_JPG, CMD_PUSH_PNG, CMD_QUERY_BLOCK, CMD_SET_CLOCK, CMD_STOP_CLOCK,
        CMD_STOP_PLAY, CMD_SYNC_PUMP_FAN, CMD_WARN_SWITCH, decrypt_header,
        decrypt_legacy_header,
    };
    use super::super::lianli_usb_link::tests::panel_at;
    use super::super::lianli_usb_link::{CONTROL_MIN_GAP, CONTROL_RELAX_AFTER, FLUSH_READ};
    use super::*;
    use std::sync::atomic::{AtomicU8, Ordering};
    use crate::transport::mock::{Event, Fail, MockBus, Reply};

    fn info(model: &Model) -> LcdInfo {
        LcdInfo {
            id: "lianli_usb_lcd:test".into(),
            name: "Lian Li screen".into(),
            vendor: "Lian Li".into(),
            driver: DRIVER.into(),
            location: "mock".into(),
            serial: None,
            firmware: None,
            width: model.width,
            height: model.height,
            shape: model.shape,
        }
    }

    fn lcd(bus: &MockBus, pid: u16) -> LianLiUsbLcd {
        let model = model_for(pid).unwrap();
        LianLiUsbLcd::new(info(&model), model, Box::new(bus.bulk()), bus.clock())
    }

    /// The command byte of a packet, in either header form.
    fn cmd_of(packet: &[u8]) -> u8 {
        decrypt_header(&packet[..512])
            .or_else(|| decrypt_legacy_header(packet))
            .expect("valid header")[0]
    }

    /// The decrypted command byte of each bulk write.
    fn commands(bus: &MockBus) -> Vec<u8> {
        bus.bulk_writes()
            .iter()
            .map(|(ep, d)| {
                assert_eq!(*ep, EP_OUT);
                cmd_of(d)
            })
            .collect()
    }

    fn be32(b: &[u8]) -> usize {
        u32::from_be_bytes(b[..4].try_into().unwrap()) as usize
    }

    /// Width and height from a PNG's header.
    fn png_size(png: &[u8]) -> (usize, usize) {
        assert_eq!(&png[1..4], b"PNG");
        (be32(&png[16..20]), be32(&png[20..24]))
    }

    fn jpeg_size(jpeg: &[u8]) -> (u32, u32) {
        let info = crate::encode::jpeg_info(jpeg).unwrap();
        (u32::from(info.width), u32::from(info.height))
    }

    fn reply(cmd: u8, level: u8) -> Vec<u8> {
        let mut r = vec![0u8; 512];
        r[0] = cmd;
        r[8] = level;
        r
    }

    /// A panel that answers every command, reporting `level` in frame replies.
    fn panel(bus: &MockBus, level: u8) {
        bus.respond(move |e| match e {
            Event::BulkWrite { data, .. } => {
                let cmd = cmd_of(data);
                let mut r = reply(cmd, level);
                if cmd == CMD_GET_VER {
                    r[8..20].copy_from_slice(b"lianlih2_1.7");
                }
                vec![Reply::Bulk(r)]
            }
            _ => vec![],
        });
    }

    #[test]
    fn h2_init_sequence_and_timeouts() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let mut l = lcd(&bus, 0xA021);
        l.start().unwrap();
        assert_eq!(
            commands(&bus),
            vec![CMD_STOP_PLAY, CMD_GET_VER, CMD_FRAME_RATE, CMD_SET_CLOCK, CMD_STOP_CLOCK, CMD_BRIGHTNESS]
        );
        assert_eq!(l.info().firmware.as_deref(), Some("lianlih2_1.7"));
        assert_eq!(l.info().shape, LcdShape::Round);
        let writes = bus.bulk_writes();
        let p = |i: usize| decrypt_header(&writes[i].1).unwrap();
        assert_eq!(p(2)[8], 30, "panel frame rate");
        assert_eq!(p(3)[15], 2, "clock mode");
        assert_eq!(p(4)[8], 0);
        assert_eq!(p(5)[8], 100, "the brightness, in case the panel was left dark");
        assert_eq!(l.mode(), Some(LcdMode::Live));
        // Every write uses the 2 s timeout; every reply read the 2 s timeout, then a
        // 5 ms drain; StopPlay is followed by the 150 ms pause.
        let ev = bus.events();
        for e in &ev {
            match e {
                Event::BulkWrite { timeout, .. } => assert_eq!(*timeout, Duration::from_secs(2)),
                Event::BulkRead { timeout, .. } => {
                    assert!(*timeout == Duration::from_secs(2) || *timeout == FLUSH_READ)
                }
                _ => {}
            }
        }
        assert_eq!(bus.sleeps(), vec![WAKE_STEP]);
    }

    #[test]
    fn first_frame_clears_layers_then_frames_are_jpeg() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let mut l = lcd(&bus, 0xA034);
        l.start().unwrap();
        bus.clear_events();
        let frame = Frame::solid(480, 480, [250, 120, 0]);
        l.show_frame(&frame).unwrap();
        l.show_frame(&frame).unwrap();
        assert_eq!(
            commands(&bus),
            vec![CMD_PUSH_PNG, CMD_PUSH_JPG, CMD_PUSH_JPG, CMD_PUSH_JPG]
        );
        let writes = bus.bulk_writes();
        // The transparent PNG: 480×480 RGBA, all zero.
        let png = &writes[0].1[512..];
        let p = decrypt_header(&writes[0].1[..512]).unwrap();
        assert_eq!(u32::from_be_bytes(p[8..12].try_into().unwrap()) as usize, png.len());
        assert_eq!(&png[1..4], b"PNG");
        assert_eq!(&png[16..24], &[0, 0, 1, 0xE0, 0, 0, 1, 0xE0]);
        // Each frame is header + JPEG in one transfer, size in the header.
        for (_, w) in &writes[1..] {
            let p = decrypt_header(&w[..512]).unwrap();
            let len = u32::from_be_bytes(p[8..12].try_into().unwrap()) as usize;
            assert_eq!(w.len(), 512 + len);
            let info = crate::encode::jpeg_info(&w[512..]).unwrap();
            assert_eq!((info.width, info.height), (480, 480));
        }
        let last = &writes[3].1[512..];
        let px = jpeg_decoder::Decoder::new(last).decode().unwrap();
        assert!(px[0] > 230 && (100..140).contains(&px[1]) && px[2] < 30, "{:?}", &px[..3]);
    }

    #[test]
    fn busy_panel_is_polled_until_the_buffer_drains() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let mut l = lcd(&bus, 0xA034);
        l.start().unwrap();
        l.show_frame(&Frame::solid(480, 480, [0, 0, 0])).unwrap();
        // The next frame reply reports level 4; QueryBlock then reports 4, 3, 2.
        let levels = std::sync::Arc::new(std::sync::Mutex::new(vec![4u8, 4, 3, 2]));
        let lv = levels.clone();
        bus.respond(move |e| match e {
            Event::BulkWrite { data, .. } => {
                let cmd = decrypt_header(&data[..512]).unwrap()[0];
                let level = lv.lock().unwrap().remove(0);
                vec![Reply::Bulk(reply(cmd, level))]
            }
            _ => vec![],
        });
        bus.clear_events();
        l.show_frame(&Frame::solid(480, 480, [0, 0, 0])).unwrap();
        assert_eq!(
            commands(&bus),
            vec![CMD_PUSH_JPG, CMD_QUERY_BLOCK, CMD_QUERY_BLOCK, CMD_QUERY_BLOCK]
        );
        assert_eq!(bus.sleeps(), vec![BUFFER_POLL, BUFFER_POLL]);
        assert!(levels.lock().unwrap().is_empty());
    }

    #[test]
    fn buffer_wait_is_bounded() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let mut l = lcd(&bus, 0xA034);
        l.start().unwrap();
        l.show_frame(&Frame::solid(480, 480, [0, 0, 0])).unwrap();
        panel(&bus, 9); // Never drains.
        bus.clear_events();
        let t0 = bus.elapsed();
        // The frame went out, but a panel that never catches up is an error.
        let r = l.show_frame(&Frame::solid(480, 480, [0, 0, 0]));
        assert!(matches!(r, Err(DeviceError::Timeout)), "{r:?}");
        let polls = commands(&bus).iter().filter(|c| **c == CMD_QUERY_BLOCK).count();
        // At most 600 polls, and no longer than 30 s (each poll here takes 55 ms:
        // the 50 ms pause plus the 5 ms drain read).
        assert!(polls <= BUFFER_POLL_CAP as usize && polls > 500, "{polls}");
        assert!(bus.elapsed() - t0 <= BUFFER_WAIT_MAX + Duration::from_millis(100));
        // Once it drains, frames go out as before.
        panel(&bus, 0);
        l.show_frame(&Frame::solid(480, 480, [0, 0, 0])).unwrap();
        // Cooling-channel replies carry no level.
        assert_eq!(buffer_level(&reply(CMD_SYNC_PUMP_FAN, 9)), None);
        assert_eq!(buffer_level(&reply(CMD_PUSH_JPG, 4)), Some(4));
        assert_eq!(buffer_level(&[0x65, 0, 0]), None);
    }

    #[test]
    fn failed_frame_write_reopens_and_resends_the_whole_packet() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let mut l = lcd(&bus, 0xA034);
        l.start().unwrap();
        l.show_frame(&Frame::solid(480, 480, [0, 0, 0])).unwrap();
        bus.clear_events();
        bus.fail_bulk_writes(1, Fail::Short(1000));
        l.show_frame(&Frame::solid(480, 480, [9, 9, 9])).unwrap();
        let ev = bus.events();
        let writes = bus.bulk_writes();
        assert_eq!(writes.len(), 2);
        assert_eq!(writes[0].1, writes[1].1, "the same whole packet, not the rest of it");
        let reopen = ev.iter().position(|e| *e == Event::Reopen).unwrap();
        let second = ev
            .iter()
            .rposition(|e| matches!(e, Event::BulkWrite { .. }))
            .unwrap();
        assert!(reopen < second);
        assert!(!ev.iter().any(|e| matches!(e, Event::ClearHalt(_))));
    }

    #[test]
    fn unplugged_device_is_given_up() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let mut l = lcd(&bus, 0xA034);
        l.start().unwrap();
        l.show_frame(&Frame::solid(480, 480, [0, 0, 0])).unwrap();
        bus.fail_bulk_writes(1, Fail::Timeout);
        bus.fail_reopens(1, Fail::Disconnected);
        let f = Frame::solid(480, 480, [1, 1, 1]);
        assert!(matches!(l.show_frame(&f), Err(DeviceError::Disconnected)));
        assert!(matches!(l.show_frame(&f), Err(DeviceError::Disconnected)));
    }

    #[test]
    fn repeated_recovery_failures_end_in_disconnect() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let mut l = lcd(&bus, 0xA034);
        l.start().unwrap();
        l.show_frame(&Frame::solid(480, 480, [0, 0, 0])).unwrap();
        let f = Frame::solid(480, 480, [1, 1, 1]);
        // Reopen keeps failing (not unplugged): clear_halt fallback, then give up.
        let mut results = Vec::new();
        for _ in 0..7 {
            bus.fail_bulk_writes(2, Fail::Stall);
            bus.fail_reopens(1, Fail::Stall);
            results.push(l.show_frame(&f).is_ok());
        }
        assert!(results.iter().all(|ok| !ok));
        assert!(matches!(l.show_frame(&f), Err(DeviceError::Disconnected)));
        assert!(bus.events().contains(&Event::ClearHalt(EP_OUT)));
    }

    #[test]
    fn brightness_off_and_stop() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let mut l = lcd(&bus, 0xA034);
        l.start().unwrap();
        bus.clear_events();
        l.set_brightness(70).unwrap();
        l.set_mode(&LcdMode::Off).unwrap();
        l.set_brightness(40).unwrap(); // Remembered, not sent while off.
        l.set_mode(&LcdMode::Live).unwrap();
        let levels: Vec<(u8, u8)> = bus
            .bulk_writes()
            .iter()
            .map(|(_, d)| {
                let p = decrypt_header(&d[..512]).unwrap();
                (p[0], p[8])
            })
            .collect();
        assert_eq!(
            levels,
            vec![(CMD_BRIGHTNESS, 70), (CMD_BRIGHTNESS, 0), (CMD_BRIGHTNESS, 40)]
        );
        bus.clear_events();
        l.stop().unwrap();
        assert!(bus.bulk_writes().is_empty(), "playback already stopped, frame kept");
        l.set_option("on_stop", &serde_json::json!("Screen off")).unwrap();
        l.stop().unwrap();
        assert_eq!(commands(&bus), vec![CMD_BRIGHTNESS]);
        assert!(l.set_mode(&LcdMode::Device).is_err());
    }

    #[test]
    fn a_panel_turned_off_at_stop_lights_up_at_the_next_start() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let levels = |bus: &MockBus| -> Vec<u8> {
            bus.bulk_writes()
                .iter()
                .map(|(_, d)| decrypt_header(&d[..512]).unwrap())
                .filter(|p| p[0] == CMD_BRIGHTNESS)
                .map(|p| p[8])
                .collect()
        };
        // Candela stops with "Screen off": the panel is left dark.
        let mut l = lcd(&bus, 0xA034);
        l.start().unwrap();
        l.set_option("on_stop", &serde_json::json!("Screen off")).unwrap();
        bus.clear_events();
        l.stop().unwrap();
        assert_eq!(levels(&bus), vec![0]);
        // The next run lights it up before the first frame, whether or not a
        // brightness is set.
        bus.clear_events();
        let mut l = lcd(&bus, 0xA034);
        l.start().unwrap();
        assert_eq!(levels(&bus), vec![100]);
        assert_eq!(l.mode(), Some(LcdMode::Live));
        // Stopped and started again (paused and resumed), it keeps its level.
        l.set_brightness(40).unwrap();
        l.set_option("on_stop", &serde_json::json!("Screen off")).unwrap();
        l.stop().unwrap();
        bus.clear_events();
        l.start().unwrap();
        l.show_frame(&Frame::solid(480, 480, [1, 2, 3])).unwrap();
        assert_eq!(levels(&bus), vec![40]);
        assert_eq!(commands(&bus).last(), Some(&CMD_PUSH_JPG));
    }

    #[test]
    fn software_rotation_on_square_panels() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let mut l = lcd(&bus, 0xA034);
        l.start().unwrap();
        l.set_option("rotation", &serde_json::json!("90")).unwrap();
        // Left half red, right half blue: turned 90° clockwise, red is on top.
        let mut rgba = Vec::new();
        for _y in 0..480 {
            for x in 0..480 {
                let c = if x < 240 { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
                rgba.extend_from_slice(&c);
            }
        }
        l.show_frame(&Frame::from_rgba(480, 480, rgba).unwrap()).unwrap();
        let w = bus.bulk_writes();
        let jpeg = &w.last().unwrap().1[512..];
        let px = jpeg_decoder::Decoder::new(jpeg).decode().unwrap();
        let at = |x: usize, y: usize| &px[(y * 480 + x) * 3..][..3];
        assert!(at(240, 10)[0] > 200, "top is red after rotation: {:?}", at(240, 10));
        assert!(at(240, 470)[2] > 200, "bottom is blue: {:?}", at(240, 470));
    }

    #[test]
    fn oled_init_and_png_frames() {
        let bus = MockBus::new();
        // StopClock is acknowledged with FF FF at bytes 8..10 on the third poll.
        let polls = std::sync::Arc::new(std::sync::Mutex::new(0));
        let p2 = polls.clone();
        bus.respond(move |e| match e {
            Event::BulkWrite { data, .. } => {
                let cmd = decrypt_header(&data[..512]).unwrap()[0];
                let mut r = reply(cmd, 0);
                if cmd == CMD_STOP_CLOCK {
                    let mut n = p2.lock().unwrap();
                    *n += 1;
                    if *n == 3 {
                        r[8] = 0xFF;
                        r[9] = 0xFF;
                    } else {
                        r[8] = 1;
                    }
                }
                vec![Reply::Bulk(r)]
            }
            _ => vec![],
        });
        let mut l = lcd(&bus, 0xA068);
        l.start().unwrap();
        assert_eq!(
            commands(&bus),
            vec![
                CMD_GET_VER,
                CMD_WARN_SWITCH,
                CMD_STOP_PLAY,
                CMD_HIDE_SHOW_FRAMES,
                CMD_SET_CLOCK,
                CMD_STOP_CLOCK,
                CMD_STOP_CLOCK,
                CMD_STOP_CLOCK,
                CMD_CLEAR_PNG,
                CMD_CLEAR_PNG,
                CMD_PUSH_JPG,
                CMD_GET_H264_BLOCK,
                CMD_BRIGHTNESS,
            ]
        );
        // 200 ms reply timeout on the OLED.
        assert!(bus.events().iter().any(
            |e| matches!(e, Event::BulkRead { timeout, .. } if *timeout == Duration::from_millis(200))
        ));
        assert_eq!(bus.sleeps(), vec![WAKE_STEP, STOP_CLOCK_POLL_GAP, STOP_CLOCK_POLL_GAP]);
        bus.clear_events();
        l.show_frame(&Frame::solid(1080, 2288, [5, 10, 200])).unwrap();
        assert_eq!(commands(&bus), vec![CMD_PUSH_PNG]);
        let w = &bus.bulk_writes()[0].1;
        let png = &w[512..];
        assert_eq!(&png[16..24], &[0, 0, 0x04, 0x38, 0, 0, 0x08, 0xF0]);
        assert!(png.len() < 1_048_576);
        assert!(l.options().iter().all(|o| o.key != "rotation"));
    }

    #[test]
    fn oled_frames_fit_the_panel_even_a_noisy_full_size_picture() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let mut l = lcd(&bus, 0xA068);
        l.start().unwrap();
        let sent = |bus: &MockBus| -> Vec<u8> {
            let w = bus.bulk_writes();
            assert_eq!(commands(bus), vec![CMD_PUSH_PNG]);
            let p = decrypt_header(&w[0].1[..512]).unwrap();
            let len = u32::from_be_bytes(p[8..12].try_into().unwrap()) as usize;
            assert_eq!(w[0].1.len(), 512 + len);
            let png = w[0].1[512..].to_vec();
            assert_eq!(&png[16..24], &[0, 0, 0x04, 0x38, 0, 0, 0x08, 0xF0], "1080×2288");
            png
        };
        // A diagonal gradient is 1.6 MB as a plain PNG; row filters keep it lossless.
        let mut rgba = Vec::with_capacity(1080 * 2288 * 4);
        for y in 0..2288u32 {
            for x in 0..1080u32 {
                rgba.extend_from_slice(&[(x * 255 / 1080) as u8, ((x + y) * 255 / 3368) as u8, (y * 255 / 2288) as u8, 255]);
            }
        }
        let gradient = Frame::from_rgba(1080, 2288, rgba).unwrap();
        bus.clear_events();
        l.show_frame(&gradient).unwrap();
        assert!(sent(&bus).len() <= 1_048_576);
        assert!(l.png.lossless());
        // Noise, the worst a picture can be: over 8 MB lossless. It goes out simplified
        // instead of failing.
        let mut s = 0x1234_5678u32;
        let mut rgba = Vec::with_capacity(1080 * 2288 * 4);
        for _ in 0..1080 * 2288 {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            rgba.extend_from_slice(&[s as u8, (s >> 8) as u8, (s >> 16) as u8, 255]);
        }
        let noisy = Frame::from_rgba(1080, 2288, rgba).unwrap();
        bus.clear_events();
        l.show_frame(&noisy).unwrap();
        let png = sent(&bus);
        assert!(png.len() <= 1_048_576, "{} bytes", png.len());
        assert!(!l.png.lossless());
    }

    #[test]
    fn every_entry_has_its_model() {
        for e in SUPPORTED {
            let m = model_for(e.pid).unwrap_or_else(|| panic!("{}", e.name));
            assert!(e.usb_bulk && e.experimental && e.vid == 0x1CBE, "{}", e.name);
            assert!(m.max_payload <= m.allow().max_payload);
            let kind = match e.pid {
                0xA021 => Kind::H2Lcd { square: false },
                0xA034 => Kind::H2Lcd { square: true },
                0xA068 => Kind::OledCurve,
                0xA065 => Kind::Lancool207,
                0xA088 | 0xA092 => Kind::Bar,
                0xA018 | 0xA019 => Kind::Flex,
                _ => Kind::FanLcd,
            };
            assert_eq!(m.kind, kind, "{}", e.name);
        }
        assert_eq!(SUPPORTED.len(), 10);
        assert!(model_for(0xA020).is_none());
    }

    #[test]
    fn lancool_207_starts_like_lian_li_linux() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let mut l = lcd(&bus, 0xA065);
        l.start().unwrap();
        assert_eq!(
            commands(&bus),
            vec![
                CMD_STOP_PLAY,
                CMD_GET_VER,
                CMD_SET_CLOCK,
                CMD_STOP_CLOCK,
                CMD_PUSH_PNG,
                CMD_PUSH_JPG,
                CMD_BRIGHTNESS
            ]
        );
        // 2 s writes, 200 ms replies.
        for e in bus.events() {
            match e {
                Event::BulkWrite { timeout, .. } => assert_eq!(timeout, Duration::from_secs(2)),
                Event::BulkRead { timeout, .. } => {
                    assert!(timeout == Duration::from_millis(200) || timeout == FLUSH_READ)
                }
                _ => {}
            }
        }
        let w = bus.bulk_writes();
        assert_eq!(png_size(&w[4].1[512..]), (720, 1472));
        assert_eq!(jpeg_size(&w[5].1[512..]), (720, 1472));
        // A landscape picture fills the panel, in the panel's own size.
        bus.clear_events();
        l.show_frame(&Frame::solid(1472, 720, [9, 9, 9])).unwrap();
        assert_eq!(commands(&bus), vec![CMD_PUSH_JPG]);
        assert_eq!(jpeg_size(&bus.bulk_writes()[0].1[512..]), (720, 1472));
        assert!(l.options().iter().all(|o| o.key != "rotation"));
    }

    #[test]
    fn universal_screen_and_vision_start_like_lian_li_linux() {
        for (pid, width) in [(0xA088, 480), (0xA092, 464)] {
            let bus = MockBus::new();
            panel(&bus, 0);
            let mut l = lcd(&bus, pid);
            l.start().unwrap();
            assert_eq!(
                commands(&bus),
                vec![
                    CMD_STOP_PLAY,
                    CMD_GET_VER,
                    CMD_FRAME_RATE,
                    CMD_GET_H264_BLOCK,
                    CMD_SET_CLOCK,
                    CMD_STOP_CLOCK,
                    CMD_PUSH_PNG,
                    CMD_PUSH_JPG,
                    CMD_BRIGHTNESS
                ]
            );
            let w = bus.bulk_writes();
            assert_eq!(decrypt_header(&w[2].1).unwrap()[8], 120, "frame rate");
            assert_eq!(png_size(&w[6].1[512..]), (width as usize, 1920));
            assert_eq!((l.info().width, l.info().height), (width, 1920));
            bus.clear_events();
            l.show_frame(&Frame::solid(width, 1920, [1, 2, 3])).unwrap();
            assert_eq!(commands(&bus), vec![CMD_PUSH_JPG]);
            assert_eq!(jpeg_size(&bus.bulk_writes()[0].1[512..]), (width, 1920));
        }
    }

    #[test]
    fn flex_lcds_reset_three_layers_before_any_reply() {
        for pid in [0xA018, 0xA019] {
            let bus = MockBus::new();
            panel(&bus, 0);
            let mut l = lcd(&bus, pid);
            l.start().unwrap();
            assert_eq!(
                commands(&bus),
                vec![CMD_GET_VER, CMD_PUSH_PNG, CMD_PUSH_JPG, CMD_CLEAR_PNG, CMD_BRIGHTNESS]
            );
            // The three layer packets go out back to back; their replies are read after.
            let ev = bus.events();
            let at: Vec<usize> = ev
                .iter()
                .enumerate()
                .filter(|(_, e)| matches!(e, Event::BulkWrite { .. }))
                .map(|(i, _)| i)
                .collect();
            assert_eq!((at[2], at[3]), (at[1] + 1, at[1] + 2));
            let w = bus.bulk_writes();
            assert_eq!(png_size(&w[1].1[512..]), (400, 400));
            assert_eq!(jpeg_size(&w[2].1[512..]), (400, 400));
            let layer = decrypt_header(&w[3].1[..512]).unwrap();
            assert_eq!(be32(&layer[8..12]), w[3].1.len() - 512, "the PNG's length");
            assert_eq!(&layer[12..16], &[0, 0, 0, 0], "at 0, 0");
            assert_eq!(png_size(&w[3].1[512..]), (360, 360));
            // Frames, and no StopPlay, not even at stop.
            bus.clear_events();
            l.show_frame(&Frame::solid(400, 400, [0, 0, 0])).unwrap();
            l.stop().unwrap();
            assert_eq!(commands(&bus), vec![CMD_PUSH_JPG]);
            assert!(l.options().iter().any(|o| o.key == "rotation"));
        }
    }

    #[test]
    fn lcd_fans_use_the_older_header_and_a_fixed_transfer() {
        for pid in [0x0005, 0x0006] {
            let bus = MockBus::new();
            panel(&bus, 0);
            let mut l = lcd(&bus, pid);
            l.start().unwrap();
            assert_eq!(commands(&bus), vec![CMD_FRAME_RATE, CMD_GET_VER, CMD_BRIGHTNESS]);
            let w = bus.bulk_writes();
            for (_, d) in &w {
                assert_eq!(d.len(), 512);
                assert!(decrypt_header(d).is_none(), "the older form");
            }
            assert_eq!(decrypt_legacy_header(&w[0].1).unwrap()[8], 120, "frame rate");
            assert_eq!(decrypt_legacy_header(&w[2].1).unwrap()[8], 100);
            assert_eq!(l.info().firmware.as_deref(), Some("lianlih2_1.7"));
            // 200 ms writes, replies awaited up to 5 s.
            for e in bus.events() {
                match e {
                    Event::BulkWrite { timeout, .. } => {
                        assert_eq!(timeout, Duration::from_millis(200))
                    }
                    Event::BulkRead { timeout, .. } => {
                        assert!(timeout == Duration::from_secs(5) || timeout == FLUSH_READ)
                    }
                    _ => {}
                }
            }
            // A frame: header, JPEG and zeros in one 102,400-byte transfer.
            bus.clear_events();
            l.show_frame(&Frame::solid(400, 400, [200, 0, 0])).unwrap();
            let w = bus.bulk_writes();
            assert_eq!(w.len(), 1);
            let packet = &w[0].1;
            assert_eq!(packet.len(), FAN_LCD_TRANSFER);
            let p = decrypt_legacy_header(packet).unwrap();
            assert_eq!(p[0], CMD_PUSH_JPG);
            let len = be32(&p[8..12]);
            assert_eq!(jpeg_size(&packet[512..512 + len]), (400, 400));
            assert!(packet[512 + len..].iter().all(|&b| b == 0));
            // The brightness follows the firmware's curve; off is 0.
            bus.clear_events();
            l.set_brightness(50).unwrap();
            l.set_brightness(37).unwrap();
            l.set_mode(&LcdMode::Off).unwrap();
            let levels: Vec<u8> = bus
                .bulk_writes()
                .iter()
                .map(|(_, d)| decrypt_legacy_header(d).unwrap()[8])
                .collect();
            assert_eq!(levels, vec![30, 20, 0]);
        }
        // Their firmware version counts only in GetVer's own reply.
        let bus = MockBus::new();
        bus.respond(|e| match e {
            Event::BulkWrite { .. } => {
                let mut r = reply(0x99, 0);
                r[8..12].copy_from_slice(b"junk");
                vec![Reply::Bulk(r)]
            }
            _ => vec![],
        });
        let mut l = lcd(&bus, 0x0005);
        l.start().unwrap();
        assert_eq!(l.info().firmware, None);
    }

    #[test]
    fn lcd_fan_brightness_curve_matches_the_firmware() {
        let anchors = [(0, 0), (25, 10), (50, 30), (75, 40), (100, 100)];
        for (percent, level) in anchors {
            assert_eq!(fan_lcd_brightness(percent), level);
        }
        assert_eq!(fan_lcd_brightness(37), 20);
        assert_eq!(fan_lcd_brightness(62), 35);
        assert_eq!(fan_lcd_brightness(200), 100);
        let mut last = 0;
        for percent in 0..=100 {
            let level = fan_lcd_brightness(percent);
            assert!(level >= last, "never darker as the percentage rises");
            last = level;
        }
    }

    fn h2_on(bus: &MockBus, link: &Arc<Link>) -> LianLiUsbLcd {
        let model = model_for(0xA034).unwrap();
        LianLiUsbLcd::on_link(info(&model), model, link.clone(), bus.clock())
    }

    /// A HydroShift II Square's screen, and its connection.
    fn h2_screen(bus: &MockBus) -> (LianLiUsbLcd, Arc<Link>) {
        let model = model_for(0xA034).unwrap();
        let link = Link::private("test", model.allow(), Box::new(bus.bulk()), bus.clock());
        (h2_on(bus, &link), link)
    }

    /// Holds a SyncPumpFan on the connection, as the pump and fan control does while
    /// the screen streams.
    fn hold_cooling(bus: &MockBus, link: &Link) {
        let packet = PacketBuilder::new(bus.clock()).sync_pump_fan(0, [255; 3]);
        link.lock().hold_cooling(packet, [255; 4]);
    }

    /// A HydroShift II whose frame replies carry no buffer level, and whose QueryBlock
    /// replies give `levels` in turn (the last one again once they run out).
    fn quiet_panel(bus: &MockBus, mut levels: Vec<u8>) {
        bus.respond(move |e| match e {
            Event::BulkWrite { data, .. } => {
                let cmd = cmd_of(data);
                if cmd != CMD_QUERY_BLOCK {
                    return vec![Reply::Bulk(vec![cmd, 0, 0])];
                }
                let level = if levels.len() > 1 {
                    levels.remove(0)
                } else {
                    levels[0]
                };
                vec![Reply::Bulk(reply(cmd, level))]
            }
            _ => vec![],
        });
    }

    #[test]
    fn a_held_pump_and_fan_command_goes_out_between_frames() {
        let bus = MockBus::new();
        let level = Arc::new(AtomicU8::new(0));
        panel_at(&bus, level.clone());
        let (mut l, link) = h2_screen(&bus);
        let frame = Frame::solid(480, 480, [0, 0, 0]);
        l.start().unwrap();
        l.show_frame(&frame).unwrap();
        // The panel reports 2: the command waits, before and after the frame.
        level.store(2, Ordering::SeqCst);
        l.show_frame(&frame).unwrap();
        hold_cooling(&bus, &link);
        bus.clear_events();
        l.show_frame(&frame).unwrap();
        assert_eq!(commands(&bus), vec![CMD_PUSH_JPG]);
        // The next frame's reply says 1: it goes out right after that frame.
        level.store(1, Ordering::SeqCst);
        bus.clear_events();
        l.show_frame(&frame).unwrap();
        assert_eq!(commands(&bus), vec![CMD_PUSH_JPG, CMD_SYNC_PUMP_FAN]);
        // At 2, the next one goes out once it has waited 3 s and 3.6 s have passed
        // since the last one: before the frame, at the level the last frame left.
        level.store(2, Ordering::SeqCst);
        hold_cooling(&bus, &link);
        bus.clear_events();
        for _ in 0..4 {
            bus.clock().sleep(Duration::from_secs(1));
            l.show_frame(&frame).unwrap();
        }
        assert_eq!(
            commands(&bus),
            vec![
                CMD_PUSH_JPG,
                CMD_PUSH_JPG,
                CMD_PUSH_JPG,
                CMD_SYNC_PUMP_FAN,
                CMD_PUSH_JPG
            ]
        );
        assert!(!link.lock().cooling_held());
    }

    #[test]
    fn a_command_held_too_long_gets_a_window_before_the_next_frame() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let (mut l, link) = h2_screen(&bus);
        let frame = Frame::solid(480, 480, [0, 0, 0]);
        l.start().unwrap();
        l.show_frame(&frame).unwrap();
        // The frames' replies stop carrying the level: the rule holds the command.
        quiet_panel(&bus, vec![2, 2, 1]);
        l.show_frame(&frame).unwrap();
        hold_cooling(&bus, &link);
        for _ in 0..2 {
            bus.clock().sleep(Duration::from_secs(1));
            l.show_frame(&frame).unwrap();
        }
        assert!(link.lock().cooling_held());
        // Held 3 s: before the next frame the screen asks the level until it is 1.
        bus.clock().sleep(CONTROL_RELAX_AFTER - Duration::from_secs(2));
        bus.clear_events();
        l.show_frame(&frame).unwrap();
        assert_eq!(
            commands(&bus),
            vec![
                CMD_QUERY_BLOCK,
                CMD_QUERY_BLOCK,
                CMD_QUERY_BLOCK,
                CMD_SYNC_PUMP_FAN,
                CMD_PUSH_JPG
            ]
        );
        assert_eq!(bus.sleeps(), vec![BUFFER_POLL, BUFFER_POLL]);
        // A panel that stays at 4 gets the window, at most a second, and the frame
        // goes out after it; the command waits on.
        quiet_panel(&bus, vec![4]);
        hold_cooling(&bus, &link);
        for _ in 0..3 {
            bus.clock().sleep(Duration::from_secs(1));
            l.show_frame(&frame).unwrap();
        }
        bus.clock().sleep(CONTROL_MIN_GAP - Duration::from_secs(3));
        bus.clear_events();
        let t0 = bus.elapsed();
        l.show_frame(&frame).unwrap();
        let cmds = commands(&bus);
        assert_eq!(cmds.last(), Some(&CMD_PUSH_JPG));
        assert!(cmds[..cmds.len() - 1].iter().all(|c| *c == CMD_QUERY_BLOCK));
        assert!(cmds.len() > 10, "{cmds:?}");
        assert!(bus.elapsed() - t0 <= COOLING_WINDOW + BUFFER_POLL + Duration::from_millis(20));
        assert!(link.lock().cooling_held());
    }

    #[test]
    fn a_panel_that_stops_answering_is_reopened_then_given_up() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let (mut l, link) = h2_screen(&bus);
        let frame = Frame::solid(480, 480, [0, 0, 0]);
        l.start().unwrap();
        l.show_frame(&frame).unwrap();
        let reopens = || bus.events().iter().filter(|e| **e == Event::Reopen).count();
        // Two missed replies are nothing.
        bus.respond(|_| vec![]);
        l.show_frame(&frame).unwrap();
        l.show_frame(&frame).unwrap();
        panel(&bus, 0);
        l.show_frame(&frame).unwrap();
        assert_eq!(reopens(), 0);
        // The third in a row: a fresh handle and the start-up. It answers again.
        bus.respond(|_| vec![]);
        l.show_frame(&frame).unwrap();
        l.show_frame(&frame).unwrap();
        bus.clear_events();
        assert!(matches!(l.show_frame(&frame), Err(DeviceError::Timeout)));
        assert_eq!(reopens(), 1);
        assert!(commands(&bus).contains(&CMD_STOP_PLAY));
        assert!(!link.armed(), "the start-up wasn't answered");
        panel(&bus, 0);
        l.show_frame(&frame).unwrap();
        // Silent for good: reopened once, then given up for everyone.
        bus.respond(|_| vec![]);
        bus.clear_events();
        let last = (0..10).map(|_| l.show_frame(&frame)).find(|r| {
            matches!(r, Err(DeviceError::Disconnected))
        });
        assert!(last.is_some());
        assert_eq!(reopens(), 1);
        assert!(link.is_gone());
    }

    #[test]
    fn a_second_start_sends_the_whole_start_up_again() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let (mut l, link) = h2_screen(&bus);
        l.start().unwrap();
        assert!(link.armed());
        let first = commands(&bus);
        l.stop().unwrap();
        bus.clear_events();
        l.start().unwrap();
        assert_eq!(commands(&bus), first);
        // A reopened handle is no longer set up for the pump and fan command.
        l.try_recover().unwrap();
        assert!(!link.armed());
    }

    #[test]
    fn a_device_that_went_away_ends_the_screen() {
        let bus = MockBus::new();
        panel(&bus, 0);
        let (mut l, link) = h2_screen(&bus);
        l.start().unwrap();
        link.mark_gone();
        let frame = Frame::solid(480, 480, [0, 0, 0]);
        assert!(matches!(l.show_frame(&frame), Err(DeviceError::Disconnected)));
        assert!(l.stop().is_ok());
    }
}
