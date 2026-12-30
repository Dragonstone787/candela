//! What the screens that only take live pictures share: [`PictureScreen`] is their
//! [`LcdDevice`], and each driver brings its protocol as a [`PictureLink`].
//!
//! - Nothing is opened before [`LcdDevice::start`]; a start after the PC slept opens
//!   the screen afresh, looked for again.
//! - A picture goes out when it changed, at most as often as the screen takes it, and
//!   a still one again only as often as the screen needs that.
//! - Rotation and brightness are done in the picture ([`Painter`]): the screens may
//!   keep their own settings for good. A backlight that is known not to be stored is
//!   set instead ([`PictureLink::backlight`]).

use super::thermalright_screens::{Painter, Pixels};
use crate::clock::Clock;
use crate::device::{FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LiveCaps};
use crate::frame::Frame;
use crate::transport::BulkIo;
use candela_core::{DeviceError, DeviceOption, DeviceResult};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Opens a screen's USB interface, looking for it afresh each time.
pub type BulkOpener = Box<dyn FnMut() -> DeviceResult<Box<dyn BulkIo>> + Send>;

/// One screen's protocol: how it is opened, takes a picture and is given back.
pub trait PictureLink: Send {
    /// Opens the screen afresh, dropping what was open, and greets it.
    fn open(&mut self) -> DeviceResult<()>;
    /// Before the first picture, and before the first after its own screen or "off".
    fn begin(&mut self) -> DeviceResult<()> {
        Ok(())
    }
    /// Sends one picture, already turned and encoded.
    fn show(&mut self, payload: &[u8]) -> DeviceResult<()>;
    /// Leaves the screen to itself. `dark`: it was turned off before.
    fn end(&mut self, dark: bool) -> DeviceResult<()> {
        let _ = dark;
        Ok(())
    }
    /// Darkens the screen, where [`Traits::can_turn_off`] says it can.
    fn darken(&mut self) -> DeviceResult<()> {
        Ok(())
    }
    /// Sets the screen's own backlight. `false`: it has none that Candela may set, so
    /// the picture is dimmed instead.
    fn backlight(&mut self, percent: u8) -> DeviceResult<bool> {
        let _ = percent;
        Ok(false)
    }
    /// Between pictures, at every keepalive: a sign of life for screens that need one.
    fn sign_of_life(&mut self) -> DeviceResult<()> {
        Ok(())
    }
    /// Whether the screen still takes pictures after one failed; if not, the live
    /// mode has to be entered again.
    fn still_live(&self) -> bool {
        true
    }
    /// The firmware version, once the screen told it.
    fn firmware(&self) -> Option<String> {
        None
    }
    /// Closes the screen. What Candela changed and it would keep is set back first.
    fn close(&mut self);
}

/// What a kind of screen can do and how often it takes pictures.
#[derive(Clone, Copy, Debug)]
pub struct Traits {
    pub max_fps: f32,
    pub default_fps: f32,
    /// A still picture goes out again this long after the last one...
    pub repeat: Duration,
    /// ...looked at this often, which is also how often it gets a sign of life.
    pub tick: Duration,
    pub has_device_mode: bool,
    pub can_turn_off: bool,
    /// While pictures stream, the device it is on gives no readings.
    pub stops_readings: bool,
    pub notes: &'static [&'static str],
}

/// A screen that takes live pictures through a [`PictureLink`].
pub struct PictureScreen<L> {
    link: L,
    info: LcdInfo,
    painter: Painter,
    traits: Traits,
    clock: Arc<dyn Clock>,
    started: bool,
    mode: Option<LcdMode>,
    /// The last frame shown, not yet turned, and what it became.
    last: Option<(Frame, Vec<u8>)>,
    sent_at: Option<Instant>,
}

impl<L: PictureLink> PictureScreen<L> {
    /// `info`'s size is set to the painter's.
    pub fn new(
        info: LcdInfo,
        link: L,
        painter: Painter,
        traits: Traits,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let mut s = Self {
            link,
            info,
            painter,
            traits,
            clock,
            started: false,
            mode: None,
            last: None,
            sent_at: None,
        };
        s.take_size();
        s
    }

    #[cfg(test)]
    pub(super) fn link(&mut self) -> &mut L {
        &mut self.link
    }

    #[cfg(test)]
    pub(super) fn painter(&mut self) -> &mut Painter {
        &mut self.painter
    }

    fn take_size(&mut self) {
        (self.info.width, self.info.height) = self.painter.size();
    }

    fn is_live(&self) -> bool {
        self.started && self.mode == Some(LcdMode::Live)
    }

    /// Gives the screen back after pictures or "off".
    fn end(&mut self) -> DeviceResult<()> {
        self.last = None;
        match self.mode.take() {
            Some(LcdMode::Live) => self.link.end(false),
            Some(LcdMode::Off) => self.link.end(true),
            _ => Ok(()),
        }
    }

    fn send(&mut self, payload: &[u8]) -> DeviceResult<()> {
        if let Some(t) = self.sent_at {
            let gap = Duration::from_secs_f32(1.0 / self.traits.max_fps);
            let wait = gap.saturating_sub(self.clock.now().saturating_duration_since(t));
            if !wait.is_zero() {
                self.clock.sleep(wait);
            }
        }
        self.sent_at = Some(self.clock.now());
        self.link.show(payload).inspect_err(|_| {
            if !self.link.still_live() {
                self.mode = None;
            }
        })
    }

    /// Shows the last frame again after a change to how it is painted.
    fn repaint(&mut self) -> DeviceResult<()> {
        let before = (self.info.width, self.info.height);
        self.take_size();
        match self.last.take() {
            // On its side now: the next frame comes in the new size.
            Some((frame, _)) if self.is_live() && before == self.painter.size() => {
                self.show_frame(&frame)
            }
            _ => Ok(()),
        }
    }
}

impl<L: PictureLink> LcdDevice for PictureScreen<L> {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        let t = &self.traits;
        LcdCapabilities {
            live: Some(LiveCaps {
                max_fps: t.max_fps,
                default_fps: t.default_fps,
                format: match self.painter.panel.pixels {
                    Pixels::Jpeg { .. } => FrameFormat::Jpeg,
                    _ => FrameFormat::Raw,
                },
            }),
            can_turn_off: t.can_turn_off,
            has_device_mode: t.has_device_mode,
            brightness: true,
            stops_readings: t.stops_readings,
            keepalive_ms: Some(t.tick.as_millis() as u32),
            notes: std::iter::once(&"Experimental: not yet tested on real hardware.")
                .chain(t.notes)
                .map(|n| n.to_string())
                .collect(),
            ..Default::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.started = false;
        self.mode = None;
        self.last = None;
        self.link.open()?;
        self.started = true;
        if let Some(version) = self.link.firmware() {
            self.info.firmware = Some(version);
        }
        Ok(())
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        if !self.is_live() {
            self.set_mode(&LcdMode::Live)?;
        }
        let payload = self.painter.payload(frame)?;
        self.send(&payload)?;
        self.last = Some((frame.clone(), payload));
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        if !self.link.backlight(percent)? && self.painter.set_brightness(percent) {
            self.repaint()?;
        }
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        if !self.started {
            return Err(DeviceError::Protocol("not started".into()));
        }
        if self.mode.as_ref() == Some(mode) {
            return Ok(());
        }
        match mode {
            LcdMode::Live => self.link.begin()?,
            LcdMode::Device if self.traits.has_device_mode => self.end()?,
            LcdMode::Off if self.traits.can_turn_off => {
                self.last = None;
                self.link.darken()?;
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
        if !self.is_live() {
            return Ok(());
        }
        self.link.sign_of_life()?;
        let now = self.clock.now();
        let still = |t: Instant| now.saturating_duration_since(t) >= self.traits.repeat;
        if !self.sent_at.is_some_and(still) {
            return Ok(());
        }
        let Some((frame, payload)) = self.last.take() else {
            return Ok(());
        };
        let sent = self.send(&payload);
        self.last = Some((frame, payload));
        sent
    }

    fn options(&self) -> Vec<DeviceOption> {
        self.painter.options()
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if self.painter.set_option(key, value)? {
            self.repaint()?;
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let given_back = if self.started { self.end() } else { Ok(()) };
        self.started = false;
        self.link.close();
        given_back
    }
}

/// When each screen was last opened, by its id.
static OPENED: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);

/// Waits until `gap` has passed since the screen `id` was last opened, also by a
/// driver that is gone by now.
pub fn wait_before_opening(id: &str, gap: Duration, clock: &dyn Clock) {
    let last = || {
        let opened = OPENED.lock().unwrap_or_else(|e| e.into_inner());
        opened.as_ref().and_then(|m| m.get(id).copied())
    };
    if let Some(t) = last() {
        let wait = gap.saturating_sub(clock.now().saturating_duration_since(t));
        if !wait.is_zero() {
            clock.sleep(wait);
        }
    }
    hold_off(id, clock);
}

/// Has the next [`wait_before_opening`] for the screen `id` count from now, as after
/// a failure.
pub fn hold_off(id: &str, clock: &dyn Clock) {
    let mut opened = OPENED.lock().unwrap_or_else(|e| e.into_inner());
    opened
        .get_or_insert_default()
        .insert(id.to_string(), clock.now());
}

/// Sends `data` whole. A transfer that was cut off leaves the screen waiting for the
/// rest, so the connection counts as gone and is opened afresh.
pub fn write_whole(
    bulk: &mut dyn BulkIo,
    endpoint: u8,
    data: &[u8],
    timeout: Duration,
) -> DeviceResult<()> {
    let why = match bulk.write(endpoint, data, timeout) {
        Ok(n) if n == data.len() => return Ok(()),
        Ok(n) => format!("{n} of {} bytes", data.len()),
        Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
        Err(e) => e.to_string(),
    };
    tracing::warn!("a write to the screen on {endpoint:#04x} was cut off ({why})");
    Err(DeviceError::Disconnected)
}

/// An [`LcdInfo`] for the drivers' tests, with an id of its own.
#[cfg(test)]
pub(super) fn test_info(driver: &str) -> LcdInfo {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    LcdInfo {
        id: format!("{driver}:test{n}"),
        name: "Test".into(),
        vendor: "Test".into(),
        driver: driver.into(),
        location: "mock".into(),
        serial: None,
        firmware: None,
        width: 0,
        height: 0,
        shape: crate::device::LcdShape::Rectangle,
    }
}

/// Hex text as bytes, padded with zeros to `len`.
#[cfg(test)]
pub(super) fn padded(text: &str, len: usize) -> Vec<u8> {
    let mut v: Vec<u8> = text
        .split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect();
    assert!(v.len() <= len);
    v.resize(len, 0);
    v
}

#[cfg(test)]
mod tests {
    use super::super::thermalright_screens::Panel;
    use super::*;
    use crate::transport::mock::MockBus;
    use serde_json::json;

    #[derive(Default)]
    struct Log {
        steps: Vec<String>,
        fail: Option<DeviceError>,
        live: bool,
        has_backlight: bool,
    }

    impl PictureLink for Log {
        fn open(&mut self) -> DeviceResult<()> {
            self.steps.push("open".into());
            Ok(())
        }
        fn begin(&mut self) -> DeviceResult<()> {
            self.live = true;
            self.steps.push("begin".into());
            Ok(())
        }
        fn show(&mut self, payload: &[u8]) -> DeviceResult<()> {
            self.steps.push(format!("show {:02x?}", &payload[..3]));
            self.fail.take().map_or(Ok(()), |e| {
                self.live = false;
                Err(e)
            })
        }
        fn end(&mut self, dark: bool) -> DeviceResult<()> {
            self.steps.push(format!("end {dark}"));
            Ok(())
        }
        fn darken(&mut self) -> DeviceResult<()> {
            self.steps.push("darken".into());
            Ok(())
        }
        fn backlight(&mut self, percent: u8) -> DeviceResult<bool> {
            if self.has_backlight {
                self.steps.push(format!("backlight {percent}"));
            }
            Ok(self.has_backlight)
        }
        fn sign_of_life(&mut self) -> DeviceResult<()> {
            self.steps.push("life".into());
            Ok(())
        }
        fn still_live(&self) -> bool {
            self.live
        }
        fn close(&mut self) {
            self.steps.push("close".into());
        }
    }

    fn screen(bus: &MockBus) -> PictureScreen<Log> {
        let traits = Traits {
            max_fps: 10.0,
            default_fps: 5.0,
            repeat: Duration::from_secs(4),
            tick: Duration::from_secs(1),
            has_device_mode: true,
            can_turn_off: true,
            stops_readings: false,
            notes: &["note"],
        };
        let painter = Painter::new(Panel::new("t", (2, 1), Pixels::Bgr888, 0));
        let info = test_info("test");
        PictureScreen::new(info, Log::default(), painter, traits, bus.clock())
    }

    fn steps(d: &mut PictureScreen<Log>) -> Vec<String> {
        std::mem::take(&mut d.link().steps)
    }

    #[test]
    fn a_session_from_start_to_stop() {
        let bus = MockBus::new();
        let mut d = screen(&bus);
        let grey = Frame::solid(2, 1, [200, 200, 200]);
        assert!(d.show_frame(&grey).is_err(), "not started");
        d.stop().unwrap();
        assert_eq!(steps(&mut d), ["close"]);
        d.start().unwrap();
        d.keepalive().unwrap();
        assert_eq!(steps(&mut d), ["open"], "nothing before a mode is chosen");
        d.set_mode(&LcdMode::Live).unwrap();
        d.set_mode(&LcdMode::Live).unwrap();
        d.show_frame(&grey).unwrap();
        assert_eq!(steps(&mut d), ["begin", "show [c8, c8, c8]"]);
        // A still picture: only once the time has come.
        d.keepalive().unwrap();
        bus.clock().sleep(Duration::from_secs(4));
        d.keepalive().unwrap();
        d.keepalive().unwrap();
        assert_eq!(steps(&mut d), ["life", "life", "show [c8, c8, c8]", "life"]);
        // Brightness and rotation repaint the same picture.
        d.set_brightness(0).unwrap();
        d.set_brightness(0).unwrap();
        d.set_option("rotation", &json!("180")).unwrap();
        assert_eq!(steps(&mut d), ["show [00, 00, 00]", "show [00, 00, 00]"]);
        d.set_option("rotation", &json!("90")).unwrap();
        assert_eq!((d.info().width, d.info().height), (1, 2));
        assert!(
            steps(&mut d).is_empty(),
            "waits for a frame of the new size"
        );
        d.set_mode(&LcdMode::Off).unwrap();
        d.keepalive().unwrap();
        d.set_mode(&LcdMode::Device).unwrap();
        d.set_mode(&LcdMode::Live).unwrap();
        d.stop().unwrap();
        assert_eq!(
            steps(&mut d),
            ["darken", "end true", "begin", "end false", "close"]
        );
        assert!(d.set_mode(&LcdMode::BuiltinWallpaper { index: 0 }).is_err());
    }

    #[test]
    fn a_backlight_that_may_be_set_leaves_the_picture_as_it_is() {
        let bus = MockBus::new();
        let mut d = screen(&bus);
        d.link().has_backlight = true;
        d.start().unwrap();
        let grey = Frame::solid(2, 1, [200, 200, 200]);
        d.show_frame(&grey).unwrap();
        steps(&mut d);
        d.set_brightness(40).unwrap();
        d.show_frame(&grey).unwrap();
        assert_eq!(steps(&mut d), ["backlight 40", "show [c8, c8, c8]"]);
    }

    #[test]
    fn frames_are_paced_and_a_wake_starts_over() {
        let bus = MockBus::new();
        let mut d = screen(&bus);
        d.start().unwrap();
        let frame = Frame::solid(2, 1, [1, 2, 3]);
        for _ in 0..4 {
            d.show_frame(&frame).unwrap();
        }
        assert!(bus.elapsed() >= Duration::from_millis(299));
        steps(&mut d);
        d.start().unwrap();
        assert_eq!(d.mode(), None);
        d.show_frame(&frame).unwrap();
        assert_eq!(steps(&mut d), ["open", "begin", "show [03, 02, 01]"]);
    }

    #[test]
    fn a_screen_isnt_opened_again_too_soon() {
        let bus = MockBus::new();
        let id = test_info("pause").id;
        let gap = Duration::from_secs(5);
        wait_before_opening(&id, gap, bus.clock().as_ref());
        assert!(bus.sleeps().is_empty());
        bus.clock().sleep(Duration::from_secs(2));
        wait_before_opening(&id, gap, bus.clock().as_ref());
        assert_eq!(
            bus.sleeps(),
            [Duration::from_secs(2), Duration::from_secs(3)]
        );
        wait_before_opening("another", gap, bus.clock().as_ref());
        assert_eq!(bus.sleeps().len(), 2);
        // Counted from a failure, however long ago it was opened.
        bus.clock().sleep(Duration::from_secs(60));
        hold_off(&id, bus.clock().as_ref());
        wait_before_opening(&id, gap, bus.clock().as_ref());
        assert_eq!(bus.sleeps().last(), Some(&gap));
    }

    #[test]
    fn a_screen_that_left_the_live_mode_is_told_to_enter_it_again() {
        let bus = MockBus::new();
        let mut d = screen(&bus);
        d.start().unwrap();
        let frame = Frame::solid(2, 1, [1, 2, 3]);
        d.show_frame(&frame).unwrap();
        d.link().fail = Some(DeviceError::Timeout);
        assert!(d.show_frame(&frame).is_err());
        assert_eq!(d.mode(), None);
    }
}
