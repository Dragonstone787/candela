//! Corsair's LCD screens that are their own USB device: the iCUE LINK LCD pump
//! cover of the TITAN coolers (`1b1c:0c4e`), the iCUE LINK XD5 and
//! XD6 ELITE LCD, one screen under one id (`0c43`),
//! the ELITE LCD pump caps (`0c33`, `0c39`), the XC7 ELITE LCD CPU block (`0c42`)
//! and the NAUTILUS LCD CAP (`0c55`, `0c57`). All are round and take 480 × 480
//! pictures.
//!
//! **Experimental**, untested on real hardware. Written from the protocol
//! description `docs/protocols/corsair-coolers-psu.md` (its part C) and Candela's
//! own code only, without reading another program's code.
//!
//! - **Pictures** are live only; none is ever stored on a screen. Each is a
//!   baseline JPEG cut into 1016-byte pieces of output report 02 and sent back to
//!   back ([`reports::pieces`]), at most ten a second (a guess, section 8) and at
//!   least one a second: the last picture goes out again when nothing new came
//!   (section 7.3; open question 5). A picture that needs more than 256 pieces is
//!   encoded again at a lower quality, or dropped.
//! - **Brightness, rotation and off** are applied to the picture itself
//!   ([`Frame::dimmed`], [`Frame::rotated`], a black picture). The screens'
//!   backlight, rotation and power-off settings are never sent (section 11): it
//!   isn't known whether a screen keeps them.
//! - **The screen's own display** (the device mode, and every stop) is the
//!   hand-back pair `03 1E 01 01`, `03 1D 00 01`.
//! - **The XC7** also has 31 LEDs, a lighting device of their own ([`xc7`]) that
//!   shares the screen's connection ([`link`]), and its liquid temperature
//!   (get-feature 18h, once a second), the screen's `aio.coolant_temp` reading and
//!   the LEDs' sensor.
//! - **Report lengths** come from the screen's report descriptor and reports are
//!   padded to them (open question 3); where interface 0 is split into several HID
//!   collections (Windows), the one declaring output report 02 is opened (open
//!   question 18).
//! - **The allow-list** ([`gate`]) passes picture pieces, the XC7's LED colours,
//!   the hand-back pair and the reads of the firmware and the liquid temperature,
//!   and nothing else; it is checked right before the driver's only write.
//!
//! Left out: the **iCUE NEXUS** (`1b8e`, 640 × 48). The description doesn't say
//! which of its interfaces takes the pictures (Open Link Hub opens it by serial
//! number, which names no interface, and reads touches from interface 0), so none
//! can be picked safely and it is never opened (open question 13). Never opened
//! either: every id of section 2.4 ([`models::NEVER`]).

pub mod gate;
pub mod link;
pub mod models;
pub mod reports;
pub mod xc7;

#[cfg(test)]
mod tests;

use self::link::{Link, Opened};
use self::models::{Model, VID};
use self::reports::{Lengths, MAX_PICTURE};
use super::SupportedLcd;
use crate::clock::{Clock, SystemClock};
use crate::device::{
    FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
use crate::encode::{JpegEncoder, JpegSettings, Subsampling};
use crate::frame::{Fit, Frame};
use crate::transport::hid::physical_key;
use crate::transport::stable_tail;
use candela_core::{DeviceError, DeviceOption, DeviceResult};
use candela_drivers::hid_util;
use hidapi::HidApi;
use std::ffi::{CStr, CString};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "corsair_lcd";

pub const VENDOR: &str = "Corsair";

/// Who else may hold a screen (section 12).
pub(crate) const HOLDERS: &str = "iCUE and its services may hold the screen; quit them and retry";

/// The pictures' width and height.
pub const SIZE: u32 = 480;

/// Pictures a second at most: Candela's start (section 8; open question 6).
const MAX_FPS: f32 = 10.0;
/// The service calls [`LcdDevice::keepalive`] every half of this.
const KEEPALIVE_MS: u32 = 500;
/// With no new picture for this long, the last one goes out again, so that one
/// goes out at least once a second (section 7.3) even with a keepalive late by
/// half its period.
const RESEND_AFTER: Duration = Duration::from_millis(700);
/// A picture made again (new brightness or rotation) waits this long after the
/// last, to keep to [`MAX_FPS`].
const PICTURE_GAP: Duration = Duration::from_millis(100);

/// The reading the service puts on its signals: the coolant (liquid) temperature.
pub const COOLANT: &str = "aio.coolant_temp";

/// Baseline JPEG at the quality Open Link Hub uses for animations (section 8),
/// 4:2:0 with components numbered 1 to 3 (the description doesn't say; open
/// question 21), and at most 256 pieces: a larger picture is encoded again at a
/// lower quality, and one that never fits is dropped.
pub const JPEG: JpegSettings = JpegSettings {
    quality: 90,
    subsampling: Subsampling::S420,
    jfif_component_ids: true,
    max_bytes: Some(MAX_PICTURE),
};

/// Largest report descriptor read (hidapi's own limit).
const DESCRIPTOR_MAX: usize = 4096;

const fn entry(model: &Model) -> SupportedLcd {
    SupportedLcd {
        driver: DRIVER,
        vendor: VENDOR,
        name: model.name,
        vid: VID,
        pid: model.pid,
        hid_interface: Some(0),
        usb_bulk: false,
        experimental: true,
    }
}

/// Devices handled by this driver: every model of [`models::MODELS`], on
/// interface 0 (section 2.3).
pub const SUPPORTED: &[SupportedLcd] = &{
    let all = models::MODELS;
    let mut out = [entry(&all[0]); models::MODELS.len()];
    let mut i = 1;
    while i < all.len() {
        out[i] = entry(&all[i]);
        i += 1;
    }
    out
};

/// A screen's stable id: the driver, its USB ids and its serial number (every
/// screen has one; section 2), else its HID path.
fn screen_id(pid: u16, serial: Option<&str>, location: &str) -> String {
    format!(
        "{DRIVER}:{VID:04x}:{pid:04x}:{}",
        stable_tail(serial, location)
    )
}

/// One Corsair screen under Candela's control.
pub struct CorsairLcd {
    info: LcdInfo,
    link: Link,
    clock: Arc<dyn Clock>,
    jpeg: JpegEncoder,
    started: bool,
    mode: Option<LcdMode>,
    brightness: u8,
    /// Degrees clockwise.
    rotation: u16,
    /// The last live frame as it came, to turn or dim it again.
    frame: Option<Frame>,
    /// The last picture sent, and when.
    sent: Option<(Vec<u8>, Instant)>,
    /// The picture is to be made again (brightness, rotation or mode changed).
    stale: bool,
}

impl CorsairLcd {
    /// The screen on `link`, with its USB serial number if it has one.
    fn on(link: Link, serial: Option<String>, clock: Arc<dyn Clock>) -> Self {
        let model = link.model();
        let location = link.location().to_string();
        let info = LcdInfo {
            id: screen_id(model.pid, serial.as_deref(), &location),
            name: model.name.into(),
            vendor: VENDOR.into(),
            driver: DRIVER.into(),
            location,
            serial,
            firmware: None,
            width: SIZE,
            height: SIZE,
            shape: LcdShape::Round,
        };
        Self {
            info,
            link,
            clock,
            jpeg: JpegEncoder::new(JPEG),
            started: false,
            mode: None,
            brightness: 100,
            rotation: 0,
            frame: None,
            sent: None,
            stale: false,
        }
    }

    /// Reads the firmware, where the screen tells it and it isn't known yet. Only
    /// an unplugged screen is an error.
    fn read_firmware(&mut self) -> DeviceResult<()> {
        if self.info.firmware.is_some() {
            return Ok(());
        }
        match self.link.firmware() {
            Ok(firmware) => self.info.firmware = firmware,
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(e) => tracing::debug!("{}: reading the firmware: {e}", self.info.name),
        }
        Ok(())
    }

    /// What the screen shows in its mode, as a JPEG: the last frame turned and
    /// dimmed, or black when off. `None` when there is nothing to show.
    fn picture(&mut self) -> DeviceResult<Option<Vec<u8>>> {
        let frame = match (&self.mode, &self.frame) {
            (Some(LcdMode::Off), _) => Frame::solid(SIZE, SIZE, [0, 0, 0]),
            (Some(LcdMode::Live), Some(f)) => f.rotated(self.rotation).dimmed(self.brightness),
            _ => return Ok(None),
        };
        self.jpeg.encode(&frame).map(Some)
    }

    /// Makes the picture for the mode and sends it.
    fn send_picture(&mut self) -> DeviceResult<()> {
        let Some(jpeg) = self.picture()? else {
            return Ok(());
        };
        self.link.send_picture(&jpeg)?;
        self.sent = Some((jpeg, self.clock.now()));
        self.stale = false;
        Ok(())
    }

    /// Sends the last picture again.
    fn send_again(&mut self) -> DeviceResult<()> {
        if let Some((jpeg, at)) = &mut self.sent {
            self.link.send_picture(jpeg)?;
            *at = self.clock.now();
        }
        Ok(())
    }
}

impl LcdDevice for CorsairLcd {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        let mut notes = vec![
            "Experimental: not yet tested on real hardware.".to_string(),
            "Brightness, rotation and off are applied to the picture: Candela never changes \
             the screen's own backlight or rotation, which it might keep."
                .to_string(),
            "Candela sends a picture at least once a second, and gives the screen back to its \
             own display when it stops."
                .to_string(),
            "iCUE drives these screens too: quit it and its services while Candela drives the \
             screen."
                .to_string(),
        ];
        if self.link.model().variant.is_xc7() {
            notes.push(
                "The block's 31 LEDs are a lighting device of their own on this USB connection; \
                 its liquid temperature is shown as the coolant temperature."
                    .to_string(),
            );
        }
        LcdCapabilities {
            live: Some(LiveCaps {
                max_fps: MAX_FPS,
                default_fps: MAX_FPS,
                format: FrameFormat::Jpeg,
            }),
            can_turn_off: true,
            has_device_mode: true,
            brightness: true,
            keepalive_ms: Some(KEEPALIVE_MS),
            notes,
            ..Default::default()
        }
    }

    /// No start message is known (section 7.3): the next picture takes the screen
    /// over.
    fn start(&mut self) -> DeviceResult<()> {
        self.read_firmware()?;
        self.started = true;
        self.mode = Some(LcdMode::Live);
        self.stale = true;
        Ok(())
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        if !self.started {
            return Err(DeviceError::Protocol("not started".into()));
        }
        if self.mode != Some(LcdMode::Live) {
            self.set_mode(&LcdMode::Live)?;
        }
        self.frame = Some(if frame.width() == SIZE && frame.height() == SIZE {
            frame.clone()
        } else {
            frame.resized(SIZE, SIZE, Fit::Cover)
        });
        self.send_picture()
    }

    /// Dims the picture, from the next one on (or the keepalive's).
    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        self.brightness = percent.min(100);
        self.stale = true;
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        match mode {
            LcdMode::Live => {
                self.mode = Some(LcdMode::Live);
                self.stale = true;
            }
            LcdMode::Off => {
                self.mode = Some(LcdMode::Off);
                if self.started {
                    self.send_picture()?;
                }
            }
            LcdMode::Device => {
                if self.started && self.mode != Some(LcdMode::Device) {
                    self.link.hand_back()?;
                }
                self.mode = Some(LcdMode::Device);
                self.sent = None;
            }
            other => return Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        }
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    /// Reads the XC7's liquid temperature (at most once a second), sends the
    /// picture again when it changed or the last went out a while ago.
    fn keepalive(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        self.link.poll_liquid()?;
        if !matches!(self.mode, Some(LcdMode::Live | LcdMode::Off)) {
            return Ok(());
        }
        let now = self.clock.now();
        let age = self
            .sent
            .as_ref()
            .map(|(_, at)| now.saturating_duration_since(*at));
        if self.stale && age.is_none_or(|a| a >= PICTURE_GAP) {
            self.send_picture()
        } else if age.is_some_and(|a| a >= RESEND_AFTER) {
            self.send_again()
        } else {
            Ok(())
        }
    }

    fn readings(&self) -> Vec<(String, f32)> {
        self.link
            .liquid()
            .map(|t| vec![(COOLANT.to_string(), t)])
            .unwrap_or_default()
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![DeviceOption::choice(
            "rotation",
            "Rotation",
            "Turns the picture (degrees clockwise). The screen's own rotation setting is \
             left alone.",
            &["0", "90", "180", "270"],
            &self.rotation.to_string(),
            "0",
        )]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        self.rotation = value.as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
        self.stale = true;
        Ok(())
    }

    /// Hands the screen back to its own display, unless it is there already.
    fn stop(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        self.started = false;
        self.sent = None;
        if self.mode == Some(LcdMode::Device) {
            return Ok(());
        }
        self.link.hand_back()?;
        self.mode = Some(LcdMode::Device);
        Ok(())
    }
}

/// The HID paths of the screen `info` belongs to that `matches` takes, `info`'s
/// own first: on Windows interface 0 may be split into several collections.
fn unit_paths(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    matches: impl Fn(&hidapi::DeviceInfo) -> bool,
) -> Vec<CString> {
    let key = physical_key(info);
    let mut paths = vec![info.path().to_owned()];
    for d in api.device_list() {
        if d.path() != info.path() && matches(d) && physical_key(d) == key {
            paths.push(d.path().to_owned());
        }
    }
    paths
}

/// Which of a screen's interfaces to open, from what their report descriptors
/// declare (`Err`: it couldn't be read): the first that declares output report 02
/// (open question 18); else the first whose descriptor couldn't be read, with the
/// lengths of section 4.3; else none, as no interface takes pictures.
fn pick(found: &[Result<Lengths, String>]) -> Option<(usize, Lengths)> {
    let declared = found.iter().enumerate().find_map(|(at, f)| match f {
        Ok(lengths) if lengths.output.is_some() => Some((at, *lengths)),
        _ => None,
    });
    declared.or_else(|| {
        found
            .iter()
            .position(Result::is_err)
            .map(|at| (at, Lengths::DESCRIBED))
    })
}

fn report_descriptor(dev: &hid_util::HidHandle) -> Result<Vec<u8>, String> {
    let mut desc = vec![0u8; DESCRIPTOR_MAX];
    let n = dev
        .get_report_descriptor(&mut desc)
        .map_err(|e| format!("reading its report descriptor: {e}"))?;
    desc.truncate(n);
    Ok(desc)
}

/// Opens the interface among `paths` that takes the pictures ([`pick`]).
fn open_unit(api: &HidApi, paths: &[CString]) -> DeviceResult<Opened> {
    let mut opened: Vec<(hid_util::HidHandle, &CStr)> = Vec::new();
    let mut first_error = None;
    for path in paths {
        match hid_util::open_path(api, path) {
            Ok(dev) => opened.push((dev, path.as_c_str())),
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    let found: Vec<Result<Lengths, String>> = opened
        .iter()
        .map(|(dev, _)| report_descriptor(dev).and_then(|d| Lengths::from_descriptor(&d)))
        .collect();
    for (f, (_, path)) in found.iter().zip(&opened) {
        if let Err(e) = f {
            tracing::debug!("{}: {e}", path.to_string_lossy());
        }
    }
    let Some((at, lengths)) = pick(&found) else {
        return Err(match first_error {
            Some(e) => open_error(e),
            None => DeviceError::Unsupported(
                "no interface of the screen declares output report 02 of 1024 bytes".into(),
            ),
        });
    };
    let (dev, path) = opened.swap_remove(at);
    Ok(Opened {
        hid: Box::new(dev),
        lengths,
        location: path.to_string_lossy().into_owned(),
    })
}

/// [`open_unit`] for a device found earlier (the XC7's LEDs open it when they
/// start).
fn open_unit_fresh(paths: &[CString]) -> DeviceResult<Opened> {
    let api = candela_drivers::hid_util::search::list_all().map_err(|e| DeviceError::Io(format!("USB HID unavailable: {e}")))?;
    open_unit(&api, paths)
}

/// An open error, naming who may hold the screen (Linux messages name the udev
/// rules instead).
fn open_error(message: String) -> DeviceError {
    if cfg!(target_os = "linux") {
        DeviceError::Io(message)
    } else {
        DeviceError::Io(format!("{message} ({HOLDERS})"))
    }
}

/// Opens the screen `info` belongs to (`entry` matched it) and reads its firmware
/// (section 7.3). The XC7's LEDs share the connection.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let model = models::find(entry.pid)
        .filter(|_| entry.vid == VID)
        .ok_or_else(|| {
            DeviceError::Unsupported(format!(
                "{:04x}:{:04x} is no screen of this driver",
                entry.vid, entry.pid
            ))
        })?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let paths = unit_paths(api, info, |d| entry.matches_hid(d));
    let link = link::connect(&physical_key(info), model, Arc::clone(&clock), || {
        open_unit(api, &paths)
    })?;
    let serial = info
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut lcd = CorsairLcd::on(link, serial, clock);
    lcd.read_firmware()?;
    Ok(Box::new(lcd))
}
