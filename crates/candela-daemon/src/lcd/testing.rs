//! A scriptable LCD for tests: capabilities chosen by the test, every call recorded,
//! and a gate that holds `start` (like the Lian Li HID models' 12-second start).

use super::{Found, LcdEnv, LcdManager, LcdSource, Managed, PreviewStore, adopt};
use crate::config::LcdSettings;
use crate::state::lock;
use candela_core::{DeviceError, DeviceOption, DeviceResult, OptionKind, SignalBus};
use candela_lcd::{
    FlashImageCaps, FlashWriteConsent, FrameFormat, Frame, HwMonitorCaps, HwMonitorLayout, HwSlot, LcdCapabilities,
    LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// One call the fake received.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    Start,
    Stop,
    Frame,
    Mode(LcdMode),
    Brightness(u8),
    Slots(Vec<HwSlot>),
    Option(String, Value),
    FlashWrite(u8),
    FlashErase(u8),
    Keepalive,
}

/// What a test can see and steer while the fake is owned by a worker.
#[derive(Clone, Default)]
pub struct Handle {
    pub calls: Arc<Mutex<Vec<Call>>>,
    /// While `true`, `start` waits.
    gate: Arc<(Mutex<bool>, Condvar)>,
    /// While `true`, `set_option` waits, once it recorded its call.
    option_gate: Arc<(Mutex<bool>, Condvar)>,
    /// `show_frame` fails with `Disconnected` while set.
    pub unplugged: Arc<AtomicBool>,
    /// `start` fails with `Disconnected` while set.
    pub gone_at_start: Arc<AtomicBool>,
    /// `show_frame` and `keepalive` panic this many more times.
    pub panics: Arc<std::sync::atomic::AtomicU32>,
    /// `set_brightness` fails with an I/O error this many more times.
    pub brightness_failures: Arc<std::sync::atomic::AtomicU32>,
    /// Flash writes and erases stop half-way while set: the slot's content is unknown,
    /// and the panel shows built-in wallpaper 0, as the ASUS driver leaves it.
    pub flash_fails: Arc<AtomicBool>,
    /// The last picture shown.
    pub shown: Arc<Mutex<Option<Frame>>>,
}

impl Handle {
    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    /// The calls apart from keepalives.
    pub fn io(&self) -> Vec<Call> {
        self.calls().into_iter().filter(|c| *c != Call::Keepalive).collect()
    }

    pub fn clear(&self) {
        self.calls.lock().unwrap().clear();
    }

    pub fn frames(&self) -> usize {
        self.calls().iter().filter(|c| **c == Call::Frame).count()
    }

    /// The last picture shown.
    pub fn shown(&self) -> Option<Frame> {
        self.shown.lock().unwrap().clone()
    }

    /// Makes `start` wait until [`Handle::release`].
    pub fn hold_start(&self) {
        *self.gate.0.lock().unwrap() = true;
    }

    pub fn release(&self) {
        *self.gate.0.lock().unwrap() = false;
        self.gate.1.notify_all();
    }

    /// Makes `set_option` wait until [`Handle::release_options`].
    pub fn hold_options(&self) {
        *self.option_gate.0.lock().unwrap() = true;
    }

    pub fn release_options(&self) {
        *self.option_gate.0.lock().unwrap() = false;
        self.option_gate.1.notify_all();
    }

    /// Panics while [`Handle::panics`] counts down.
    fn maybe_panic(&self) {
        if self
            .panics
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            panic!("FakeLcd: a bug in the driver");
        }
    }

    fn record(&self, c: Call) {
        self.calls.lock().unwrap().push(c);
    }
}

pub struct FakeLcd {
    info: LcdInfo,
    caps: LcdCapabilities,
    pub handle: Handle,
    mode: Option<LcdMode>,
    on_stop: String,
    readings: Vec<(String, f32)>,
    oled: bool,
    rotation: String,
}

fn info(id: &str, driver: &str, w: u32, h: u32, shape: LcdShape) -> LcdInfo {
    LcdInfo {
        id: id.into(),
        name: format!("Fake {id}"),
        vendor: "Test".into(),
        driver: driver.into(),
        location: format!("fake {id}"),
        serial: None,
        firmware: None,
        width: w,
        height: h,
        shape,
    }
}

impl FakeLcd {
    /// A small round AIO screen that takes live frames and can go back to its own
    /// screen (like the Lian Li HID models), with a shape option and readings.
    pub fn aio(id: &str) -> Self {
        Self {
            info: info(id, "fake_aio", 64, 64, LcdShape::Rectangle),
            caps: LcdCapabilities {
                live: Some(LiveCaps {
                    max_fps: 24.0,
                    default_fps: 10.0,
                    format: FrameFormat::Jpeg,
                }),
                can_turn_off: true,
                has_device_mode: true,
                brightness: true,
                keepalive_ms: Some(1000),
                ..Default::default()
            },
            handle: Handle::default(),
            mode: None,
            on_stop: "AIO's own screen".into(),
            readings: vec![("aio.coolant_temp".into(), 30.5), ("aio.pump_rpm".into(), 2500.0)],
            oled: false,
            rotation: "0".into(),
        }
    }

    /// A live screen that can't go back to its own picture (like the HydroShift II).
    pub fn usb(id: &str) -> Self {
        let mut f = Self::aio(id);
        f.info.driver = "lianli_usb_lcd".into();
        f.caps.has_device_mode = false;
        f.caps.keepalive_ms = None;
        f.readings.clear();
        f
    }

    /// A panel like the ASUS motherboard LCD: hardware monitor, wallpapers,
    /// animations, flash slots, no live frames.
    pub fn panel(id: &str) -> Self {
        Self {
            info: info(id, "fake_panel", 72, 128, LcdShape::Rectangle),
            caps: LcdCapabilities {
                hw_monitor: Some(HwMonitorCaps {
                    layouts: vec![
                        HwMonitorLayout {
                            id: "single".into(),
                            name: "Single".into(),
                            slots: 1,
                            themes: vec![],
                            default_slots: vec![HwSlot::new("CPU", "{cpu.temp:0} °C")],
                        },
                        HwMonitorLayout { id: "triple".into(), name: "Triple".into(), slots: 3, themes: vec![], default_slots: vec![] },
                        HwMonitorLayout { id: "multi".into(), name: "Multi".into(), slots: 5, themes: vec![3], default_slots: vec![] },
                    ],
                    themes: vec![1, 2, 3, 4],
                    label_max_bytes: 8,
                    value_max_bytes: 12,
                    max_update_hz: 2.0,
                }),
                builtin_wallpapers: 6,
                builtin_animations: 2,
                flash_images: Some(FlashImageCaps { slots: 4, width: 72, height: 128 }),
                can_turn_off: true,
                brightness: true,
                keepalive_ms: Some(500),
                ..Default::default()
            },
            handle: Handle::default(),
            mode: None,
            on_stop: "Built-in wallpaper".into(),
            readings: Vec::new(),
            oled: false,
            rotation: "0".into(),
        }
    }

    /// [`FakeLcd::panel`] with the streaming firmware: live pictures as well.
    pub fn live_panel(id: &str) -> Self {
        let mut f = Self::panel(id);
        f.caps.live = Self::aio(id).caps.live;
        f
    }

    /// The X870E Extreme's panel, not in the record of streaming firmware.
    pub fn extreme(tail: &str) -> Self {
        let mut f = Self::panel(&format!("asus_rog_lcd:0b05:1c83:{tail}"));
        f.info.driver = "asus_rog_lcd".into();
        f
    }

    pub fn round(mut self) -> Self {
        self.info.shape = LcdShape::Round;
        self
    }

    /// With a serial number, as USB screens report one.
    pub fn with_serial(mut self, serial: &str) -> Self {
        self.info.serial = Some(serial.into());
        self
    }

    /// Without an Off of its own.
    pub fn without_off(mut self) -> Self {
        self.caps.can_turn_off = false;
        self
    }

    /// An OLED panel.
    pub fn oled(mut self) -> Self {
        self.oled = true;
        self
    }
}

impl LcdDevice for FakeLcd {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn oled(&self) -> bool {
        self.oled
    }

    fn capabilities(&self) -> LcdCapabilities {
        self.caps.clone()
    }

    fn start(&mut self) -> DeviceResult<()> {
        let (lock, cv) = &*self.handle.gate;
        let mut held = lock.lock().unwrap();
        while *held {
            held = cv.wait(held).unwrap();
        }
        drop(held);
        self.handle.record(Call::Start);
        if self.handle.gone_at_start.load(Ordering::SeqCst) {
            return Err(DeviceError::Disconnected);
        }
        if self.caps.live.is_some() {
            self.mode = Some(LcdMode::Live);
        }
        Ok(())
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        if self.caps.live.is_none() {
            return Err(DeviceError::Unsupported("live frames".into()));
        }
        if self.handle.unplugged.load(Ordering::SeqCst) {
            return Err(DeviceError::Disconnected);
        }
        self.handle.maybe_panic();
        assert_eq!(
            (frame.width(), frame.height()),
            (self.info.width, self.info.height)
        );
        self.handle.record(Call::Frame);
        *self.handle.shown.lock().unwrap() = Some(frame.clone());
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        self.handle.record(Call::Brightness(percent));
        let failures = &self.handle.brightness_failures;
        if failures.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
            return Err(DeviceError::Io("brightness write failed".into()));
        }
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        self.handle.record(Call::Mode(mode.clone()));
        self.mode = Some(mode.clone());
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn set_hw_monitor_slots(&mut self, slots: &[HwSlot]) -> DeviceResult<()> {
        self.handle.record(Call::Slots(slots.to_vec()));
        Ok(())
    }

    fn write_image_to_flash(&mut self, slot: u8, image: &Frame, _consent: FlashWriteConsent) -> DeviceResult<()> {
        assert_eq!((image.width(), image.height()), (self.info.width, self.info.height));
        self.handle.record(Call::FlashWrite(slot));
        if self.handle.flash_fails.load(Ordering::SeqCst) {
            self.mode = Some(LcdMode::BuiltinWallpaper { index: 0 });
            return Err(DeviceError::Timeout);
        }
        self.mode = Some(LcdMode::FlashImage { slot });
        Ok(())
    }

    fn erase_flash_image(&mut self, slot: u8, _consent: FlashWriteConsent) -> DeviceResult<()> {
        self.handle.record(Call::FlashErase(slot));
        self.mode = Some(LcdMode::BuiltinWallpaper { index: 0 });
        if self.handle.flash_fails.load(Ordering::SeqCst) {
            return Err(DeviceError::Timeout);
        }
        Ok(())
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.handle.maybe_panic();
        self.handle.record(Call::Keepalive);
        Ok(())
    }

    fn readings(&self) -> Vec<(String, f32)> {
        self.readings.clone()
    }

    fn options(&self) -> Vec<DeviceOption> {
        let shape = match self.info.shape {
            LcdShape::Round => "Round",
            LcdShape::Rectangle => "Square",
        };
        let choice = |key: &str, options: &[&str], value: &str, default: &str| DeviceOption {
            key: key.into(),
            label: key.into(),
            help: String::new(),
            kind: OptionKind::Choice {
                options: options.iter().map(|s| s.to_string()).collect(),
            },
            value: value.into(),
            default: default.into(),
            group: None,
            on_device: false,
            for_now: false,
        };
        vec![
            choice("on_stop", &["AIO's own screen", "Built-in wallpaper", "Screen off"], &self.on_stop, "AIO's own screen"),
            choice("shape", &["Square", "Round"], shape, "Square"),
            choice("rotation", &["0", "90", "180", "270"], &self.rotation, "0"),
        ]
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let opt = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let v = opt.check(value)?;
        self.handle.record(Call::Option(key.into(), v.clone()));
        let (gate, cv) = &*self.handle.option_gate;
        let mut held = gate.lock().unwrap();
        while *held {
            held = cv.wait(held).unwrap();
        }
        drop(held);
        let s = v.as_str().unwrap_or_default().to_string();
        match key {
            "shape" => {
                self.info.shape = if s == "Round" { LcdShape::Round } else { LcdShape::Rectangle };
            }
            // Only remembered, used with the next picture (as Lian Li's screens do).
            "rotation" => self.rotation = s,
            _ => self.on_stop = s,
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.handle.record(Call::Stop);
        Ok(())
    }
}

pub fn env() -> LcdEnv {
    LcdEnv {
        signals: Arc::new(Mutex::new(SignalBus::new())),
        texts: Arc::default(),
        // A folder that isn't there: no pictures.
        pictures: Arc::new(super::pictures::Pictures::new(std::env::temp_dir().join("candela-no-pictures"))),
        slots_written: Arc::new(super::slots_written::SlotsWritten::in_memory()),
        running: Arc::new(|_: &str| false),
        lighting: Arc::default(),
    }
}

/// [`env`] with the programs `running` (a list the test changes) running.
pub fn env_running(running: Arc<Mutex<Vec<String>>>) -> LcdEnv {
    LcdEnv {
        running: Arc::new(move |name: &str| lock(&running).iter().any(|p| crate::osd::same_program(p, name))),
        ..env()
    }
}

/// Waits up to 3 s for `ok`.
pub fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ok() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl LcdManager {
    /// As if the last search had found settings under a panel's former id.
    pub(crate) fn moved_for_test(&self, from: &str, to: &str) {
        lock(&self.moved).push((from.into(), to.into()));
    }

    /// Adds a screen the way a rescan does.
    pub(crate) fn adopt_for_test(&self, device: Box<dyn LcdDevice>, settings: &LcdSettings, env: &LcdEnv) {
        let mut notes = Vec::new();
        let location = device.info().location.clone();
        let m: Managed = adopt(
            Found {
                device,
                source: LcdSource::Hid,
                location,
                experimental: true,
                preview: None::<Arc<PreviewStore>>,
                viewers: false,
            },
            settings,
            env,
            (&self.panel, &self.away),
            &mut notes,
        );
        assert!(notes.is_empty(), "{notes:?}");
        self.lock().push(m);
    }
}
