//! The LCD screen model: what every LCD driver implements.
//!
//! An LCD screen is not a lighting device, so it has its own trait,
//! [`LcdDevice`], shaped like [`candela_core::Device`]: a stable [`LcdInfo`],
//! [`LcdCapabilities`] the website can render controls from, `start`/`stop`, driver
//! options, and [`DeviceError`] for failures. Each screen is owned by one worker
//! thread, so drivers may block on I/O, always with timeouts.
//!
//! Rules every LCD driver follows:
//! - Never write the device's flash from [`LcdDevice::start`], [`LcdDevice::show_frame`],
//!   [`LcdDevice::set_hw_monitor_slots`], [`LcdDevice::keepalive`] or [`LcdDevice::stop`].
//!   Only [`LcdDevice::write_image_to_flash`] and [`LcdDevice::erase_flash_image`] may,
//!   and they need a [`FlashWriteConsent`].
//! - Respect the device's pacing inside the driver; the caller only promises not to
//!   exceed [`LiveCaps::max_fps`] and [`HwMonitorCaps::max_update_hz`].

use std::time::Duration;
use crate::frame::Frame;
use candela_core::{DeviceError, DeviceOption, DeviceResult};
use serde::{Deserialize, Serialize};

/// Outline of the visible area.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LcdShape {
    /// A rectangular panel: square (480×480) or tall (720×1280).
    Rectangle,
    /// A round panel: only the circle inscribed in the frame is visible.
    Round,
}

/// Static description of an LCD screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LcdInfo {
    /// Stable, unique id, used as the key in configuration: driver name plus the
    /// USB serial number, or the USB port path when there is none.
    pub id: String,
    /// Human-readable product name.
    pub name: String,
    pub vendor: String,
    /// Name of the driver that controls it.
    pub driver: String,
    /// Where it is connected (HID path, USB bus and port).
    pub location: String,
    pub serial: Option<String>,
    pub firmware: Option<String>,
    /// Native resolution in pixels, in the orientation frames are sent.
    pub width: u32,
    pub height: u32,
    pub shape: LcdShape,
}

impl LcdInfo {
    /// Its name for a line of the log or an error: in quotes when somebody gave it (see
    /// [`candela_core::device::said`]).
    pub fn said(&self) -> String {
        candela_core::device::said(&self.id, &self.name)
    }
}

/// How a live frame travels to the device. Drivers encode frames themselves; this
/// is for information (the website can show it, the daemon can estimate bandwidth).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameFormat {
    Jpeg,
    Png,
    /// Pixels as they are (RGB565, blue-green-red, or one bit a pixel), as serial
    /// screens and the Arctis Nova Pro bases take them.
    Raw,
}

/// Live frames: the host renders every frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveCaps {
    /// Never call [`LcdDevice::show_frame`] more often than this.
    pub max_fps: f32,
    /// A good rate for dashboards: smooth enough, cheap on CPU and USB.
    pub default_fps: f32,
    pub format: FrameFormat,
}

/// One built-in hardware-monitor layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HwMonitorLayout {
    /// Stable key, used in [`LcdMode::HardwareMonitor`].
    pub id: String,
    pub name: String,
    /// Number of label/value slots the layout shows.
    pub slots: u8,
    /// Themes this layout works with; empty means all of [`HwMonitorCaps::themes`].
    #[serde(default)]
    pub themes: Vec<u8>,
    /// The slots the layout starts with, as templates the service fills in (such
    /// as `{cpu.temp:0} °C`); empty means the service's own defaults. Screens
    /// that only show a few kinds of value (a digit display) set them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub default_slots: Vec<HwSlot>,
}

/// A hardware monitor drawn by the device itself from host-supplied strings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HwMonitorCaps {
    pub layouts: Vec<HwMonitorLayout>,
    /// Theme numbers the firmware accepts.
    pub themes: Vec<u8>,
    /// Longest label in UTF-8 bytes; longer labels are cut at a character boundary.
    pub label_max_bytes: usize,
    /// Longest value in UTF-8 bytes.
    pub value_max_bytes: usize,
    /// Never call [`LcdDevice::set_hw_monitor_slots`] more often than this.
    pub max_update_hz: f32,
}

/// Images stored in the device's flash memory.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlashImageCaps {
    /// Slot numbers are `0..slots`.
    pub slots: u8,
    /// Size the image is converted to before upload.
    pub width: u32,
    pub height: u32,
}

/// What an LCD screen can do. The website builds its controls from this.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LcdCapabilities {
    /// Host-rendered frames, or `None` when the device cannot take them.
    pub live: Option<LiveCaps>,
    /// Built-in hardware-monitor screens fed with label/value strings.
    pub hw_monitor: Option<HwMonitorCaps>,
    /// Number of built-in wallpapers ([`LcdMode::BuiltinWallpaper`]).
    pub builtin_wallpapers: u8,
    /// Number of built-in animations ([`LcdMode::BuiltinAnimation`]).
    pub builtin_animations: u8,
    /// Images stored in flash ([`LcdMode::FlashImage`], [`LcdDevice::write_image_to_flash`]).
    pub flash_images: Option<FlashImageCaps>,
    /// [`LcdMode::Off`] is supported.
    pub can_turn_off: bool,
    /// [`LcdMode::Device`] returns to the device's own screen.
    pub has_device_mode: bool,
    /// Backlight brightness 0..=100 is supported.
    pub brightness: bool,
    /// While live pictures stream, the device the screen is on gives no readings,
    /// maybe until it loses power. The website says so at the screen's switch.
    #[serde(default)]
    pub stops_readings: bool,
    /// If set, call [`LcdDevice::keepalive`] at least this often (milliseconds).
    pub keepalive_ms: Option<u32>,
    /// Free-form notes shown in the UI.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// What the screen shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum LcdMode {
    /// Screen off.
    Off,
    /// The device's own screen (firmware UI, default wallpaper).
    Device,
    /// Frames from the host through [`LcdDevice::show_frame`].
    Live,
    /// A wallpaper built into the firmware.
    BuiltinWallpaper { index: u8 },
    /// An animation built into the firmware.
    BuiltinAnimation { index: u8 },
    /// An image the user stored in flash.
    FlashImage { slot: u8 },
    /// The firmware's hardware monitor; feed it with [`LcdDevice::set_hw_monitor_slots`].
    HardwareMonitor { layout: String, theme: u8 },
}

impl LcdMode {
    /// Whether the screen depends on the host to stay correct in this mode
    /// (frames or slot values stop updating when the host goes away).
    pub fn needs_host(&self) -> bool {
        matches!(self, LcdMode::Live | LcdMode::HardwareMonitor { .. })
    }
}

/// One label/value pair of a built-in hardware monitor, for example
/// `("GPU POWER", "512 W")`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HwSlot {
    pub label: String,
    pub value: String,
}

impl HwSlot {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
        }
    }
}

/// Permission to write the device's flash memory.
///
/// Flash wears out and a failed write can leave a slot corrupt, so the drivers'
/// flash operations take this token. Create it **only** in direct response to a
/// user action (a request from the website's "Upload to flash" button), never from
/// a timer, a render loop, a profile switch or startup code.
#[derive(Debug)]
#[must_use]
pub struct FlashWriteConsent {
    _private: (),
}

impl FlashWriteConsent {
    /// The user just asked for this flash write.
    pub fn from_user_action() -> Self {
        Self { _private: () }
    }
}

/// An LCD screen under host control.
pub trait LcdDevice: Send {
    fn info(&self) -> &LcdInfo;

    fn capabilities(&self) -> LcdCapabilities;

    /// Takes control: wakes and initialises the screen. Never writes flash.
    fn start(&mut self) -> DeviceResult<()>;

    /// Shows one frame (live-capable screens only). The frame must have the size in
    /// [`LcdDevice::info`]. The driver encodes it with the device's own settings.
    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        let _ = frame;
        Err(DeviceError::Unsupported("live frames".into()))
    }

    /// Backlight brightness in percent.
    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        let _ = percent;
        Err(DeviceError::Unsupported("brightness".into()))
    }

    /// Switches what the screen shows.
    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()>;

    /// The mode the screen is in now, as far as the driver knows.
    fn mode(&self) -> Option<LcdMode> {
        None
    }

    /// Sets the label/value strings of the built-in hardware monitor, slot 0 first.
    fn set_hw_monitor_slots(&mut self, slots: &[HwSlot]) -> DeviceResult<()> {
        let _ = slots;
        Err(DeviceError::Unsupported("hardware monitor".into()))
    }

    /// **Writes flash.** Stores `image` in flash slot `slot` and shows it. Converts
    /// the image to the device's format and size first (cover fit).
    fn write_image_to_flash(
        &mut self,
        slot: u8,
        image: &Frame,
        consent: FlashWriteConsent,
    ) -> DeviceResult<()> {
        let _ = (slot, image, consent);
        Err(DeviceError::Unsupported("flash images".into()))
    }

    /// **Writes flash.** Erases the image in flash slot `slot`.
    fn erase_flash_image(&mut self, slot: u8, consent: FlashWriteConsent) -> DeviceResult<()> {
        let _ = (slot, consent);
        Err(DeviceError::Unsupported("flash images".into()))
    }

    /// Called between frames at least every [`LcdCapabilities::keepalive_ms`]: health
    /// checks, recovery, delayed setting writes.
    fn keepalive(&mut self) -> DeviceResult<()> {
        Ok(())
    }

    /// How long the live picture may stand before the same one is sent again, for a
    /// screen that could leave its live mode unnoticed while nothing changes.
    /// `None`: an unchanged picture is never sent again.
    fn live_refresh(&self) -> Option<Duration> {
        None
    }

    /// The panel is an OLED, whose pixels wear where the same picture stands for
    /// long: the service moves and dims a still dashboard on it (unless the driver
    /// protects it itself).
    fn oled(&self) -> bool {
        false
    }

    /// Values the device reports, such as an AIO's coolant temperature, as
    /// `(signal name, value)`. Empty when it reports none.
    fn readings(&self) -> Vec<(String, f32)> {
        Vec::new()
    }

    /// Driver settings the user can change, with current values.
    fn options(&self) -> Vec<DeviceOption> {
        Vec::new()
    }

    /// Changes one option from [`LcdDevice::options`]. May be called before `start`.
    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let _ = value;
        Err(DeviceError::Unsupported(format!("no option {key}")))
    }

    /// Releases control and returns the screen to the device's own mode where the
    /// protocol allows it (see the driver's notes). Never writes flash.
    fn stop(&mut self) -> DeviceResult<()>;
}

/// Cuts `s` to at most `max` UTF-8 bytes without splitting a character.
pub fn truncate_utf8(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_serialise_tagged() {
        let m = LcdMode::HardwareMonitor {
            layout: "triple".into(),
            theme: 2,
        };
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(v["mode"], "hardware_monitor");
        assert_eq!(v["layout"], "triple");
        let back: LcdMode = serde_json::from_value(v).unwrap();
        assert_eq!(back, m);
        let off: LcdMode = serde_json::from_str(r#"{"mode":"off"}"#).unwrap();
        assert_eq!(off, LcdMode::Off);
        assert!(LcdMode::Live.needs_host());
        assert!(!LcdMode::FlashImage { slot: 1 }.needs_host());
    }

    #[test]
    fn truncation_keeps_whole_characters() {
        assert_eq!(truncate_utf8("45.0\u{2103}", 5), "45.0");
        assert_eq!(truncate_utf8("45.0\u{2103}", 7), "45.0\u{2103}");
        assert_eq!(truncate_utf8("abc", 10), "abc");
        assert_eq!(truncate_utf8("äöü", 3), "ä");
    }
}
