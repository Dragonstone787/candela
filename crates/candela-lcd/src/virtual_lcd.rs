//! A virtual LCD for demo mode and for trying layouts without hardware. It keeps the
//! last frame so the website can show it as a preview.

use crate::device::{
    FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
use crate::frame::Frame;
use candela_core::{DeviceError, DeviceResult};
use std::sync::{Arc, Mutex};

/// The last frame a [`VirtualLcd`] received, shared with whoever shows previews.
pub type SharedFrame = Arc<Mutex<Option<Frame>>>;

/// A screen that only remembers what it was shown.
pub struct VirtualLcd {
    info: LcdInfo,
    last: SharedFrame,
    mode: LcdMode,
    brightness: u8,
}

impl VirtualLcd {
    pub fn new(id: &str, name: &str, width: u32, height: u32, shape: LcdShape) -> Self {
        Self {
            info: LcdInfo {
                id: format!("virtual_lcd:{id}"),
                name: name.into(),
                vendor: "Candela".into(),
                driver: "virtual_lcd".into(),
                location: "virtual".into(),
                serial: None,
                firmware: None,
                width,
                height,
                shape,
            },
            last: Arc::new(Mutex::new(None)),
            mode: LcdMode::Live,
            brightness: 100,
        }
    }

    /// A handle to the last frame shown.
    pub fn last_frame(&self) -> SharedFrame {
        self.last.clone()
    }

    pub fn brightness(&self) -> u8 {
        self.brightness
    }
}

impl LcdDevice for VirtualLcd {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        LcdCapabilities {
            live: Some(LiveCaps {
                max_fps: 30.0,
                default_fps: 10.0,
                format: FrameFormat::Jpeg,
            }),
            can_turn_off: true,
            brightness: true,
            notes: vec!["Virtual screen for trying layouts without hardware.".into()],
            ..Default::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        Ok(())
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        if (frame.width(), frame.height()) != (self.info.width, self.info.height) {
            return Err(DeviceError::Protocol("frame size does not match the screen".into()));
        }
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(frame.clone());
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        self.brightness = percent.min(100);
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        match mode {
            LcdMode::Live | LcdMode::Off => {
                self.mode = mode.clone();
                Ok(())
            }
            other => Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        }
    }

    fn mode(&self) -> Option<LcdMode> {
        Some(self.mode.clone())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_frame() {
        let mut v = VirtualLcd::new("a", "Preview", 4, 4, LcdShape::Round);
        let last = v.last_frame();
        v.show_frame(&Frame::solid(4, 4, [1, 2, 3])).unwrap();
        assert_eq!(last.lock().unwrap().as_ref().unwrap().pixel(0, 0), Some([1, 2, 3]));
        assert!(v.show_frame(&Frame::solid(5, 4, [0, 0, 0])).is_err());
        assert!(v.set_mode(&LcdMode::FlashImage { slot: 0 }).is_err());
        v.set_brightness(150).unwrap();
        assert_eq!(v.brightness(), 100);
    }
}
