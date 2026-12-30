//! The screens of manufacturers' devices: Candela draws and encodes the pictures, the
//! package's module sends them (`candela_picture`).
//!
//! A screen has the thread every screen has (`lcd/worker.rs`), and shares its device's
//! module with the device's own thread; it ends when the device is closed.

pub use crate::state::lock;
use candela_core::{DeviceError, DeviceResult};
use candela_lcd::{FrameFormat, Frame, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps};
use candela_maker::device::MakerScreen;
use candela_maker::manifest::PictureFormat;
use candela_maker::screen::Encoder;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The screens of a package's open devices.
pub type Screens = Arc<Mutex<Vec<MakerScreen>>>;

/// How often a screen looks whether its device is still open, while nothing changes.
const LOOK_EVERY_MS: u32 = 1000;
/// A good rate for dashboards, where the screen can do more.
const USUAL_FPS: f32 = 30.0;

pub struct MakerLcd {
    info: LcdInfo,
    on: MakerScreen,
    encoder: Encoder,
    mode: Option<LcdMode>,
    brightness: u8,
}

impl MakerLcd {
    pub fn new(on: MakerScreen) -> Self {
        let (s, d) = (&on.screen, &on.device);
        let info = LcdInfo {
            id: on.id(),
            name: format!("{} {}", d.name, s.name),
            vendor: d.vendor.clone(),
            driver: d.driver.clone(),
            location: place(&d.id),
            serial: d.serial.clone(),
            firmware: d.firmware.clone(),
            width: s.width,
            height: s.height,
            shape: if s.round { LcdShape::Round } else { LcdShape::Rectangle },
        };
        let encoder = Encoder::new(s);
        Self { info, on, encoder, mode: None, brightness: 100 }
    }
}

/// Where a screen of device `id` is, among the places of all screens.
fn place(id: &str) -> String {
    format!("device:{id}")
}

impl LcdDevice for MakerLcd {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        let s = &self.on.screen;
        let format = if s.format == PictureFormat::Jpeg { FrameFormat::Jpeg } else { FrameFormat::Raw };
        LcdCapabilities {
            live: Some(LiveCaps { max_fps: s.fps, default_fps: s.fps.min(USUAL_FPS), format }),
            can_turn_off: s.brightness,
            has_device_mode: true,
            brightness: s.brightness,
            keepalive_ms: Some(LOOK_EVERY_MS),
            ..LcdCapabilities::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.set_mode(&LcdMode::Live)
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        let picture = self.encoder.encode(frame)?;
        // (A module that crashed was started afresh: it has to hear about the screen again.)
        if self.mode.is_none() {
            self.set_mode(&LcdMode::Live)?;
        }
        self.on.show(&picture).inspect_err(|_| self.mode = None)
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        if !self.on.screen.brightness {
            return Err(DeviceError::Unsupported("brightness".into()));
        }
        self.brightness = percent.min(100);
        if self.mode == Some(LcdMode::Live) { self.on.set(Some(self.brightness)) } else { Ok(()) }
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        match mode {
            LcdMode::Live => self.on.set(Some(self.brightness))?,
            LcdMode::Off if self.on.screen.brightness => self.on.set(Some(0))?,
            LcdMode::Device => self.on.set(None)?,
            _ => return Err(DeviceError::Unsupported("this mode".into())),
        }
        self.mode = Some(mode.clone());
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        if self.on.is_open() { Ok(()) } else { Err(DeviceError::Disconnected) }
    }

    fn live_refresh(&self) -> Option<Duration> {
        self.on.screen.again_every_ms.map(|ms| Duration::from_millis(ms.into()))
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // (With its device closed there is nothing left to tell it.)
        if self.on.is_open() { self.on.set(None) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::makers::tests::screen_package;
    use candela_maker::MakerDevice;
    use candela_maker::device::Found;
    use candela_maker::practice::Practice;
    use serde_json::json;

    #[test]
    fn pictures_go_out_in_the_screens_own_format() {
        let shown = |format: &str, turned: u16| {
            let p = screen_package(json!({ "format": format, "turned": turned, "brightness": true }));
            let io = Practice::default();
            let got = io.got.clone();
            let found = Found { id: "maker_example:1209:0001:A".into(), ..Found::default() };
            let d = MakerDevice::open(&p, &p.manifest.products[0], found, io, true).unwrap();
            let mut lcd = MakerLcd::new(d.screens().remove(0));
            assert_eq!((lcd.info().id.as_str(), lcd.info().name.as_str()), ("maker_example:1209:0001:A:front", "Hub Pro Front"));
            assert!(lcd.capabilities().brightness && lcd.capabilities().live.is_some());
            lcd.start().unwrap();
            lcd.set_brightness(40).unwrap();
            // Red, with a blue corner at the left top.
            let mut rgba = [248, 4, 0, 255].repeat(32 * 16);
            rgba[..3].copy_from_slice(&[0, 0, 255]);
            lcd.show_frame(&Frame::from_rgba(32, 16, rgba).unwrap()).unwrap();
            lcd.stop().unwrap();
            let sent: Vec<Vec<u8>> = got.lock().unwrap().drain(..).collect();
            assert_eq!(sent.iter().map(|m| m[..2].to_vec()).filter(|m| m[0] == 0xB1).collect::<Vec<_>>(), [[0xB1, 100], [0xB1, 40], [0xB1, 0xFF]]);
            drop(d);
            assert!(matches!(lcd.keepalive(), Err(DeviceError::Disconnected)) && lcd.stop().is_ok());
            sent[2][1..].to_vec()
        };
        let red = |m: &[u8], n| m[m.len() - n..].to_vec();
        let (low, high) = (shown("rgb565", 0), shown("rgb565_high_first", 0));
        assert_eq!((low.len(), &low[..4], red(&low, 2)), (1024, &[0x1F, 0, 0x20, 0xF8][..], vec![0x20, 0xF8]));
        assert_eq!((&high[..2], red(&high, 2)), (&[0, 0x1F][..], vec![0xF8, 0x20]));
        assert_eq!(&shown("rgb888", 0)[..6], [0, 0, 255, 248, 4, 0]);
        assert_eq!(shown("bgr888", 180)[1530..], [0, 4, 248, 255, 0, 0], "turned: its corner comes last");
        let jpeg = shown("jpeg", 90);
        assert_eq!((&jpeg[..2], &jpeg[jpeg.len() - 2..]), (&[0xFF, 0xD8][..], &[0xFF, 0xD9][..]));
    }
}
