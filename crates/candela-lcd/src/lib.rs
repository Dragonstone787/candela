//! LCD screens for Candela: the motherboard's LCD panel and AIO pump-head screens.
//!
//! "LCD screens" here are small displays on hardware. They are not "screens" in the
//! rest of Candela, which means monitors (for the screen-capture effect).
//!
//! - [`device`]: the [`LcdDevice`] trait every LCD driver implements: info,
//!   capabilities (live frames, a built-in hardware monitor, flash images), modes,
//!   brightness, and flash writes that need a [`FlashWriteConsent`].
//! - [`drivers`]: ASUS ROG motherboard LCD (X870E Extreme), DeepCool's digital status
//!   displays on coolers and cases (HID), Corsair's LCD screens (iCUE LINK and ELITE LCD
//!   pump caps, XD5 ELITE LCD, XC7 ELITE LCD block, NAUTILUS LCD CAP; HID), Lian Li
//!   HydroShift LCD / Galahad II LCD / Vision (HID), Lian Li HydroShift II LCD Circle /
//!   Square and OLED Curve (USB bulk), NZXT Kraken coolers' screens (HID with a USB bulk
//!   interface for frames). All experimental until tested on real hardware. Also lighting
//!   devices ([`candela_core::Device`]) that share a connection with their screen
//!   ([`detect_lighting`]): the Galahad II LCD / Vision's pump-head and fan lighting and
//!   the XC7 ELITE LCD's LEDs. Thermalright's digital cooler displays (LED digits, driven
//!   as a built-in hardware monitor) and its HID LCD coolers (nine sizes, told by the
//!   screen), and the one that is a USB disk to the system ([`detect_disk`]). And Turing
//!   Smart Screens and XuanFang panels on USB serial ports
//!   ([`detect_serial`]). And Elgato Stream Decks (HID), one picture seen through the
//!   keys, off until the user turns them on ([`drivers::off_at_first`]). And coolers'
//!   screens that only take live pictures: DeepCool's on raw USB and
//!   ASUS's Ryujin II and III Extreme (HID and raw USB, off at first too), ID-COOLING's
//!   (HID), Valkyrie's (raw USB) and Thermaltake's (HID; one is on the Tower 500 case).
//!   And the screens of MSI's Coreliquid S and X coolers (HID, off at first), which draw
//!   a page of numbers themselves.
//! - [`segment`]: what digit displays share: label/value slots read as a sensor, a
//!   number and a unit, seven-segment digits, colours by level.
//! - [`render`]: the dashboard renderer: a JSON [`render::Layout`] plus live values
//!   in, a [`Frame`] out.
//! - [`encode`]: JPEG and PNG encoding with per-device settings.
//! - [`picture`]: pictures for dashboards: PNG, JPEG and GIF files read within
//!   limits and encoded again, and animations that play at their own timing.
//! - [`transport`]: HID (`hidapi`) and USB bulk (`nusb`) behind small traits, plus a
//!   scripted mock used by the tests.
//! - [`virtual_lcd`]: a screen without hardware, for demo mode and previews.
//!
//! # Driving a screen
//!
//! Give each screen its own thread (drivers block on USB with timeouts):
//!
//! ```no_run
//! use candela_lcd::{LcdDevice, render::{Renderer, defaults}};
//! # fn run(mut lcd: Box<dyn LcdDevice>, signals: impl Fn() -> std::collections::BTreeMap<String, f32>) {
//! lcd.start().unwrap();
//! let info = lcd.info().clone();
//! let caps = lcd.capabilities();
//! if let Some(live) = caps.live {
//!     let layout = defaults::default_layout(info.width, info.height, info.shape);
//!     let mut renderer = Renderer::new(info.width, info.height, info.shape, layout).unwrap();
//!     let interval = std::time::Duration::from_secs_f32(1.0 / live.default_fps.min(live.max_fps));
//!     loop {
//!         let frame = renderer.render(&signals());
//!         if lcd.show_frame(&frame).is_err() { break; }
//!         lcd.keepalive().ok();
//!         std::thread::sleep(interval);
//!     }
//! }
//! lcd.stop().ok();
//! # }
//! ```

pub mod clock;
pub mod device;
pub mod drivers;
pub mod encode;
pub mod frame;
pub mod picture;
pub mod render;
pub mod segment;
pub mod transport;
pub mod virtual_lcd;

pub use device::{
    FlashImageCaps, FlashWriteConsent, FrameFormat, HwMonitorCaps, HwMonitorLayout, HwSlot,
    LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
pub use drivers::{
    DetectOptions, DetectedLcd, DetectedLighting, SupportedLcd, SupportedLighting, detect,
    detect_lighting, lighting_driven, supported_lcds, supported_lighting,
};
pub use drivers::{detect_serial, supported_serial_lcds};
pub use drivers::{detect_disk, supported_disk_lcds};
pub use frame::{Fit, Frame};
