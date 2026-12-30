//! Dashboard windows: screens that are windows on a monitor (a small second
//! display, a case-side panel) rather than LCDs. Their dashboards are drawn like
//! any screen's, but only while a window shows them: the Candela app's full-screen
//! window on Windows, or the website's `#/screen/<id>` page in any browser. Both
//! fetch the pictures from `GET /api/lcds/{id}/preview`, and that is what counts as
//! watching (see [`PreviewStore::watch`](super::PreviewStore::watch)). With no window
//! open, the screen's worker sleeps and nothing is drawn.

use candela_core::DeviceResult;
use candela_lcd::{Frame, FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps};
use serde::{Deserialize, Serialize};

/// The driver of dashboard windows.
pub const DRIVER: &str = "window";
/// Their ids: `window:1`, `window:2`, …
const ID_PREFIX: &str = "window:";
/// At most this many dashboard windows.
pub const MAX_WINDOWS: usize = 8;
/// Each side is at least this many pixels…
pub const MIN_SIDE: u32 = 64;
/// …and at most this many…
pub const MAX_SIDE: u32 = 7680;
/// …and the picture at most this many pixels (2560 × 1600), so drawing stays
/// cheap: a bigger monitor gets a smaller picture of the same shape, stretched.
pub const MAX_PIXELS: u32 = 2560 * 1600;
/// The longest name, in characters.
pub const MAX_NAME: usize = 60;

/// One dashboard window as configured (`window_screens` in config.json). Its
/// dashboard settings are the screen's, under `lcds` like every screen's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowScreen {
    pub id: String,
    pub name: String,
    /// The picture's size in pixels.
    pub width: u32,
    pub height: u32,
}

/// The id of a new window: the lowest number not taken.
pub fn next_id(windows: &[WindowScreen]) -> String {
    (1..)
        .map(|n| format!("{ID_PREFIX}{n}"))
        .find(|id| !windows.iter().any(|w| w.id == *id))
        .expect("a free number")
}

/// Checks a picture size; the error says what is allowed.
pub fn check_size(width: u32, height: u32) -> Result<(), String> {
    let side = MIN_SIDE..=MAX_SIDE;
    if !side.contains(&width) || !side.contains(&height) {
        return Err(format!("width and height must be {MIN_SIDE} to {MAX_SIDE} pixels"));
    }
    if u64::from(width) * u64::from(height) > u64::from(MAX_PIXELS) {
        return Err(format!(
            "{width} × {height} is more than {MAX_PIXELS} pixels (2560 × 1600); choose a smaller size of \
             the same shape: the window stretches the picture to the monitor"
        ));
    }
    Ok(())
}

/// A name without the spaces around it; an error when it is empty, too long or
/// has control characters.
pub fn tidy_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("the name is empty".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!("the name is longer than {MAX_NAME} characters"));
    }
    if name.chars().any(char::is_control) {
        return Err("the name has control characters".into());
    }
    Ok(name.to_string())
}

/// The screen behind a dashboard window. It takes the pictures the worker draws
/// and does nothing with them: the worker keeps each one as the screen's preview,
/// which is what the windows fetch.
struct WindowLcd {
    info: LcdInfo,
    mode: Option<LcdMode>,
}

/// The screen of one dashboard window.
pub fn device(w: &WindowScreen) -> Box<dyn LcdDevice> {
    Box::new(WindowLcd {
        info: LcdInfo {
            id: w.id.clone(),
            name: w.name.clone(),
            vendor: "Candela".into(),
            driver: DRIVER.into(),
            location: "window".into(),
            serial: None,
            firmware: None,
            width: w.width,
            height: w.height,
            shape: LcdShape::Rectangle,
        },
        mode: None,
    })
}

impl LcdDevice for WindowLcd {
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
            notes: vec![
                "A window on a monitor. Open it from the Candela icon's menu (Windows), or open this \
                 screen's window page in any browser and make it full screen. Candela draws it only \
                 while a window shows it."
                    .into(),
            ],
            ..Default::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        Ok(())
    }

    fn show_frame(&mut self, _frame: &Frame) -> DeviceResult<()> {
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        self.mode = Some(mode.clone());
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: &str) -> WindowScreen {
        WindowScreen {
            id: id.into(),
            name: "Side panel".into(),
            width: 1920,
            height: 480,
        }
    }

    #[test]
    fn new_windows_take_the_lowest_free_number() {
        assert_eq!(next_id(&[]), "window:1");
        assert_eq!(next_id(&[window("window:1"), window("window:3")]), "window:2");
        assert_eq!(next_id(&[window("window:2"), window("window:1")]), "window:3");
    }

    #[test]
    fn sizes_and_names_are_checked() {
        assert!(check_size(1920, 480).is_ok());
        assert!(check_size(2560, 1600).is_ok());
        assert!(check_size(800, 480).is_ok());
        assert!(check_size(63, 480).is_err());
        assert!(check_size(7681, 64).is_err());
        let big = check_size(3840, 2160).unwrap_err();
        assert!(big.contains("smaller size of the same shape"), "{big}");
        assert_eq!(tidy_name("  Side panel ").unwrap(), "Side panel");
        assert!(tidy_name("   ").is_err());
        assert!(tidy_name(&"x".repeat(61)).is_err());
        assert!(tidy_name("a\nb").is_err());
    }

    #[test]
    fn the_screen_takes_live_pictures_and_dashboards_suit_its_shape() {
        let mut d = device(&window("window:1"));
        assert_eq!(d.info().driver, DRIVER);
        assert_eq!((d.info().width, d.info().height), (1920, 480));
        let caps = d.capabilities();
        assert!(caps.live.is_some() && caps.can_turn_off && !caps.brightness);
        d.start().unwrap();
        d.show_frame(&Frame::solid(1920, 480, [0, 0, 0])).unwrap();
        d.set_mode(&LcdMode::Live).unwrap();
        assert_eq!(d.mode(), Some(LcdMode::Live));
        assert_eq!(super::super::default_mode(d.info(), &caps), crate::config::LcdModeName::Dashboard);
    }
}
