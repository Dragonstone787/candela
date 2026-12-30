//! Virtual LCD screens for demo mode, so the website can be tried without hardware:
//!
//! - "Virtual AIO screen": a 480×480 square screen like the Galahad II LCD's that
//!   takes live frames (the crate's [`VirtualLcd`]), reporting a simulated coolant
//!   temperature and pump and fan speeds like a Lian Li AIO. Being square, it shows
//!   the square dashboards by default. (The AIO's lighting is the demo's
//!   `virtual:aio` lighting device.)
//! - "Virtual motherboard LCD": a 720×1280 panel that behaves like the ASUS ROG
//!   motherboard LCD (built-in hardware monitor, wallpapers, animations, flash slots,
//!   no live frames). It draws an impression of what the real panel would show into
//!   the preview, and keeps "flash" images in memory.

use super::PreviewStore;
use candela_core::{DeviceError, DeviceOption, DeviceResult, OptionKind};
use candela_lcd::device::truncate_utf8;
use candela_lcd::render::{Layout, Renderer};
use candela_lcd::virtual_lcd::VirtualLcd;
use candela_lcd::{
    Fit, FlashImageCaps, FlashWriteConsent, Frame, HwMonitorCaps, HwMonitorLayout, HwSlot, LcdCapabilities, LcdDevice,
    LcdInfo, LcdMode, LcdShape,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const AIO_ID: &str = "virtual_lcd:aio";
pub const PANEL_ID: &str = "virtual_lcd:motherboard";

pub fn virtual_aio() -> Box<dyn LcdDevice> {
    Box::new(VirtualAio {
        inner: VirtualLcd::new("aio", "Virtual AIO screen", 480, 480, LcdShape::Rectangle),
        started: Instant::now(),
    })
}

pub fn virtual_panel(preview: Arc<PreviewStore>) -> Box<dyn LcdDevice> {
    Box::new(VirtualPanel::new(preview))
}

/* ───────────────────────── Virtual AIO screen ───────────────────────── */

struct VirtualAio {
    inner: VirtualLcd,
    started: Instant,
}

impl LcdDevice for VirtualAio {
    fn info(&self) -> &LcdInfo {
        self.inner.info()
    }

    fn capabilities(&self) -> LcdCapabilities {
        let mut caps = self.inner.capabilities();
        caps.notes.push(
            "Reports a simulated coolant temperature and pump and fan speeds as the aio.* signals.".into(),
        );
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.inner.start()
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        self.inner.show_frame(frame)
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        self.inner.set_brightness(percent)
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        self.inner.set_mode(mode)
    }

    fn mode(&self) -> Option<LcdMode> {
        self.inner.mode()
    }

    fn readings(&self) -> Vec<(String, f32)> {
        let t = self.started.elapsed().as_secs_f32();
        let round = |v: f32, step: f32| (v / step).round() * step;
        vec![
            ("aio.coolant_temp".into(), round(31.0 + 1.6 * (t / 40.0).sin(), 0.1)),
            ("aio.pump_rpm".into(), round(2650.0 + 35.0 * (t / 7.0).sin(), 1.0)),
            ("aio.fan_rpm".into(), round(1180.0 + 60.0 * (t / 23.0).sin(), 1.0)),
        ]
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.inner.stop()
    }
}

/* ───────────────────────── Virtual motherboard panel ───────────────────────── */

const WIDTH: u32 = 720;
const HEIGHT: u32 = 1280;
const WALLPAPERS: u8 = 6;
const ANIMATIONS: u8 = 2;
const FLASH_SLOTS: u8 = 4;
const THEMES: [u8; 4] = [1, 2, 3, 4];
const LABEL_MAX: usize = 17;
const VALUE_MAX: usize = 43;
/// Animations are redrawn this often (they only exist in the preview).
const ANIMATION_STEP: Duration = Duration::from_millis(900);

/// The hardware-monitor layouts: id, name, slots, themes (empty: all).
const LAYOUTS: [(&str, &str, u8, &[u8]); 4] = [
    ("single", "Single (1 large dial)", 1, &[]),
    ("dual", "Dual (2 gauges)", 2, &[]),
    ("triple", "Triple (3 gauges)", 3, &[]),
    ("multi", "Multi (5 gauges, theme 3)", 5, &[3]),
];

const ON_STOP: [&str; 4] = ["Built-in wallpaper", "Built-in animation", "Screen off", "Leave as is"];

struct VirtualPanel {
    info: LcdInfo,
    preview: Arc<PreviewStore>,
    mode: Option<LcdMode>,
    brightness: u8,
    slots: Vec<HwSlot>,
    flash: Vec<Option<Frame>>,
    standby_wallpaper: bool,
    on_stop: &'static str,
    started: Instant,
    drawn_at: Option<Instant>,
}

impl VirtualPanel {
    fn new(preview: Arc<PreviewStore>) -> Self {
        Self {
            info: LcdInfo {
                id: PANEL_ID.into(),
                name: "Virtual motherboard LCD".into(),
                vendor: "Candela".into(),
                driver: super::VIRTUAL_DRIVER.into(),
                location: "virtual".into(),
                serial: None,
                firmware: None,
                width: WIDTH,
                height: HEIGHT,
                shape: LcdShape::Rectangle,
            },
            preview,
            mode: None,
            brightness: 100,
            slots: Vec::new(),
            flash: vec![None; FLASH_SLOTS as usize],
            standby_wallpaper: false,
            on_stop: ON_STOP[0],
            started: Instant::now(),
            drawn_at: None,
        }
    }

    /// Draws what the real panel would roughly show into the preview.
    fn redraw(&mut self) {
        self.drawn_at = Some(Instant::now());
        let frame = match &self.mode {
            None | Some(LcdMode::Off) => None,
            Some(LcdMode::FlashImage { slot }) => match self.flash.get(*slot as usize) {
                Some(Some(f)) => Some(f.clone()),
                _ => render(empty_slot_layout(*slot), &HashMap::new()),
            },
            Some(LcdMode::BuiltinWallpaper { index }) => render(wallpaper_layout(*index), &HashMap::new()),
            Some(LcdMode::BuiltinAnimation { index }) => {
                render(animation_layout(*index, self.started.elapsed().as_secs_f32()), &HashMap::new())
            }
            Some(LcdMode::HardwareMonitor { layout, theme }) => {
                let (json, values) = monitor_layout(layout, *theme, &self.slots);
                render(json, &values)
            }
            Some(LcdMode::Live | LcdMode::Device) => None,
        };
        let b = self.brightness as u32;
        self.preview.set(frame.map(|f| {
            if b >= 100 {
                return f;
            }
            let (w, h) = (f.width(), f.height());
            let mut px = f.into_rgba();
            for p in px.chunks_exact_mut(4) {
                for c in &mut p[..3] {
                    *c = (*c as u32 * b / 100) as u8;
                }
            }
            Frame::from_rgba(w, h, px).expect("same size")
        }));
    }

    fn check_flash(&self, slot: u8) -> DeviceResult<()> {
        if slot >= FLASH_SLOTS {
            return Err(DeviceError::Unsupported(format!(
                "flash slot {slot} (slots are 0..{FLASH_SLOTS})"
            )));
        }
        Ok(())
    }
}

impl LcdDevice for VirtualPanel {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        LcdCapabilities {
            live: None,
            hw_monitor: Some(HwMonitorCaps {
                layouts: LAYOUTS
                    .iter()
                    .map(|(id, name, slots, themes)| HwMonitorLayout {
                        id: (*id).into(),
                        name: (*name).into(),
                        slots: *slots,
                        themes: themes.to_vec(),
                        default_slots: Vec::new(),
                    })
                    .collect(),
                themes: THEMES.to_vec(),
                label_max_bytes: LABEL_MAX,
                value_max_bytes: VALUE_MAX,
                max_update_hz: 2.0,
            }),
            builtin_wallpapers: WALLPAPERS,
            builtin_animations: ANIMATIONS,
            flash_images: Some(FlashImageCaps {
                slots: FLASH_SLOTS,
                width: WIDTH,
                height: HEIGHT,
            }),
            can_turn_off: true,
            has_device_mode: false,
            brightness: true,
            stops_readings: false,
            keepalive_ms: Some(500),
            notes: vec![
                "Virtual panel for trying Candela without hardware. It behaves like the ASUS ROG \
                 motherboard LCD: a built-in hardware monitor fed with Candela's values, \
                 wallpapers, animations and flash slots (kept in memory). The preview is an \
                 impression; the real panel draws its own."
                    .into(),
            ],
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        self.brightness = percent.min(100);
        self.redraw();
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        let mode = match mode {
            LcdMode::Off => LcdMode::Off,
            LcdMode::BuiltinWallpaper { index } if *index < WALLPAPERS => mode.clone(),
            LcdMode::BuiltinAnimation { index } if *index < ANIMATIONS => mode.clone(),
            LcdMode::FlashImage { slot } if *slot < FLASH_SLOTS => mode.clone(),
            LcdMode::HardwareMonitor { layout, theme } => {
                let Some((id, _, _, themes)) = LAYOUTS.iter().find(|l| l.0 == layout) else {
                    return Err(DeviceError::Unsupported(format!("hardware-monitor layout {layout:?}")));
                };
                if !THEMES.contains(theme) {
                    return Err(DeviceError::Unsupported(format!("theme {theme}")));
                }
                let theme = themes.first().copied().unwrap_or(*theme);
                LcdMode::HardwareMonitor {
                    layout: (*id).into(),
                    theme,
                }
            }
            LcdMode::Live => {
                return Err(DeviceError::Unsupported(
                    "live frames need a patched panel firmware; Candela uses stock firmware only".into(),
                ));
            }
            other => return Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        };
        self.mode = Some(mode);
        self.redraw();
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn set_hw_monitor_slots(&mut self, slots: &[HwSlot]) -> DeviceResult<()> {
        let slots: Vec<HwSlot> = slots
            .iter()
            .map(|s| HwSlot::new(truncate_utf8(&s.label, LABEL_MAX), truncate_utf8(&s.value, VALUE_MAX)))
            .collect();
        if slots != self.slots {
            self.slots = slots;
            if matches!(self.mode, Some(LcdMode::HardwareMonitor { .. })) {
                self.redraw();
            }
        }
        Ok(())
    }

    fn write_image_to_flash(&mut self, slot: u8, image: &Frame, _consent: FlashWriteConsent) -> DeviceResult<()> {
        self.check_flash(slot)?;
        self.flash[slot as usize] = Some(image.resized(WIDTH, HEIGHT, Fit::Cover));
        tracing::info!("{}: stored an image in flash slot {slot} (in memory)", self.info.name);
        self.set_mode(&LcdMode::FlashImage { slot })
    }

    fn erase_flash_image(&mut self, slot: u8, _consent: FlashWriteConsent) -> DeviceResult<()> {
        self.check_flash(slot)?;
        self.flash[slot as usize] = None;
        self.set_mode(&LcdMode::BuiltinWallpaper { index: 0 })
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        if matches!(self.mode, Some(LcdMode::BuiltinAnimation { .. }))
            && self.drawn_at.is_none_or(|t| t.elapsed() >= ANIMATION_STEP)
        {
            self.redraw();
        }
        Ok(())
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![
            DeviceOption::boolean(
                "standby_wallpaper",
                "Wallpaper in sleep",
                "Keep the default wallpaper lit on standby power while the PC sleeps or is off. \
                 The real panel probably stores this, so it is only sent with brightness changes.",
                self.standby_wallpaper,
                false,
            ),
            DeviceOption {
                key: "on_stop".into(),
                label: "When Candela stops".into(),
                help: "What the panel shows when Candela exits while it shows the hardware monitor \
                       (its values would freeze)."
                    .into(),
                kind: OptionKind::Choice {
                    options: ON_STOP.iter().map(|s| s.to_string()).collect(),
                },
                value: self.on_stop.into(),
                default: ON_STOP[0].into(),
                group: None,
                on_device: false,
                for_now: false,
            },
        ]
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let opt = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let v = opt.check(value)?;
        match key {
            "standby_wallpaper" => self.standby_wallpaper = v.as_bool().unwrap_or(false),
            _ => {
                let s = v.as_str().unwrap_or_default();
                self.on_stop = ON_STOP.iter().copied().find(|o| *o == s).unwrap_or(ON_STOP[0]);
            }
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        if self.mode.as_ref().is_some_and(LcdMode::needs_host) {
            match self.on_stop {
                "Built-in animation" => self.set_mode(&LcdMode::BuiltinAnimation { index: 0 })?,
                "Screen off" => self.set_mode(&LcdMode::Off)?,
                "Leave as is" => {}
                _ => self.set_mode(&LcdMode::BuiltinWallpaper { index: 0 })?,
            }
        }
        Ok(())
    }
}

/* ───────────────────────── The panel's pictures ───────────────────────── */

fn render(json: Value, values: &HashMap<String, f32>) -> Option<Frame> {
    let layout: Layout = match serde_json::from_value(json) {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!("virtual panel picture: {e}");
            return None;
        }
    };
    let mut r = Renderer::new(WIDTH, HEIGHT, LcdShape::Rectangle, layout).ok()?;
    Some(r.render_at(values, Duration::ZERO))
}

/// Literal text for a layout's `text` element (braces are placeholders there).
fn literal(s: &str) -> String {
    s.replace('{', "{{").replace('}', "}}")
}

fn accent(theme: u8) -> &'static str {
    match theme {
        2 => "#2fd1ff",
        3 => "#ffb000",
        4 => "#a970ff",
        _ => "#ff3b4e",
    }
}

fn backdrop(color: &str, center: [f32; 2]) -> Value {
    json!({ "type": "radial_gradient", "center": center, "radius": 1.25,
            "stops": [ { "pos": 0, "color": format!("{color}38") }, { "pos": 0.55, "color": "#0a0c11" },
                       { "pos": 1, "color": "#040508" } ] })
}

/// A gauge range for a value string, from its unit (decoration only).
fn gauge_range(value: &str) -> (f32, f32) {
    if value.contains('°') {
        (20.0, 100.0)
    } else if value.contains('%') {
        (0.0, 100.0)
    } else if value.contains('W') {
        (0.0, 600.0)
    } else if value.to_ascii_lowercase().contains("rpm") {
        (0.0, 4000.0)
    } else {
        (0.0, 100.0)
    }
}

fn leading_number(s: &str) -> Option<f32> {
    let t: String = s
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    t.parse().ok()
}

/// The built-in hardware monitor: one to five gauges with the slots' strings.
fn monitor_layout(layout: &str, theme: u8, slots: &[HwSlot]) -> (Value, HashMap<String, f32>) {
    let color = accent(theme);
    let slot = |i: usize| slots.get(i).cloned().unwrap_or_default();
    let mut values = HashMap::new();
    let mut elements = vec![json!({ "type": "text", "text": "HARDWARE MONITOR", "pos": [0.5, 0.045],
                                    "size": 0.032, "color": "#ffffff70" })];
    // Sizes are fractions of the shorter side (the width); `k` turns them into
    // fractions of the height.
    let k = WIDTH as f32 / HEIGHT as f32;
    let mut gauge = |i: usize, center: [f32; 2], radius: f32, label_size: f32, value_size: f32| {
        let s = slot(i);
        let (min, max) = gauge_range(&s.value);
        if let Some(v) = leading_number(&s.value) {
            values.insert(format!("s{i}"), v);
        }
        elements.push(json!({ "type": "ring", "value": format!("s{i}"), "min": min, "max": max,
            "center": center, "radius": radius, "thickness": radius * 0.11, "track": "#ffffff14",
            "colors": [ { "pos": 0, "color": color } ] }));
        elements.push(json!({ "type": "text", "text": literal(&s.label), "pos": [0.5, center[1] - radius * k * 0.36],
            "size": label_size, "color": "#ffffffa0", "max_width": radius * 1.3 }));
        elements.push(json!({ "type": "text", "text": literal(&s.value), "pos": [0.5, center[1] + radius * k * 0.12],
            "size": value_size, "max_width": radius * 1.45 }));
    };
    match layout {
        "single" => gauge(0, [0.5, 0.45], 0.38, 0.06, 0.12),
        "dual" => {
            gauge(0, [0.5, 0.28], 0.28, 0.05, 0.1);
            gauge(1, [0.5, 0.71], 0.28, 0.05, 0.1);
        }
        "triple" => {
            for (i, y) in [0.2, 0.5, 0.8].into_iter().enumerate() {
                gauge(i, [0.5, y], 0.2, 0.042, 0.075);
            }
        }
        _ => {
            for i in 0..5 {
                let y = 0.15 + i as f32 * 0.17;
                let s = slot(i);
                let (min, max) = gauge_range(&s.value);
                if let Some(v) = leading_number(&s.value) {
                    values.insert(format!("s{i}"), v);
                }
                elements.push(json!({ "type": "rect", "rect": [0.06, y - 0.07, 0.88, 0.14],
                    "fill": "#ffffff0a", "corner": 0.04 }));
                elements.push(json!({ "type": "text", "text": literal(&s.label), "pos": [0.12, y - 0.028],
                    "size": 0.045, "align": "left", "color": "#ffffffa0", "max_width": 0.55 }));
                elements.push(json!({ "type": "text", "text": literal(&s.value), "pos": [0.12, y + 0.022],
                    "size": 0.075, "align": "left", "max_width": 0.55 }));
                elements.push(json!({ "type": "ring", "value": format!("s{i}"), "min": min, "max": max,
                    "center": [0.8, y], "radius": 0.075, "thickness": 0.02, "sweep": 360, "start_angle": 0,
                    "track": "#ffffff14", "colors": [ { "pos": 0, "color": color } ] }));
            }
        }
    }
    let json = json!({ "background": backdrop(color, [0.5, 0.25]), "smoothing_ms": 0, "elements": elements });
    (json, values)
}

const WALLPAPER_COLORS: [(&str, &str); 6] = [
    ("#3e5bff", "#ff3b6b"),
    ("#ff3b4e", "#ff9a3c"),
    ("#12b5b0", "#2fd1ff"),
    ("#ffb000", "#ff5e3a"),
    ("#a970ff", "#3e9bff"),
    ("#8a9099", "#d9dce0"),
];

fn caption(text: &str) -> Value {
    json!({ "type": "text", "text": text, "pos": [0.5, 0.955], "size": 0.03, "color": "#ffffff58" })
}

fn wallpaper_layout(index: u8) -> Value {
    let (a, b) = WALLPAPER_COLORS[index as usize % WALLPAPER_COLORS.len()];
    json!({
        "background": { "type": "linear_gradient", "angle": 160,
                        "stops": [ { "pos": 0, "color": format!("{a}66") }, { "pos": 0.5, "color": "#07080c" },
                                   { "pos": 1, "color": format!("{b}55") } ] },
        "elements": [
            { "type": "circle", "center": [0.5, 0.42], "radius": 0.36, "stroke": format!("{a}55"), "stroke_width": 0.006 },
            { "type": "circle", "center": [0.5, 0.42], "radius": 0.27, "stroke": format!("{b}40"), "stroke_width": 0.004 },
            { "type": "circle", "center": [0.5, 0.42], "radius": 0.1, "fill": format!("{a}30") },
            caption(&format!("Built-in wallpaper {}", index + 1))
        ]
    })
}

fn animation_layout(index: u8, t: f32) -> Value {
    let (a, b) = WALLPAPER_COLORS[(index as usize * 2 + 1) % WALLPAPER_COLORS.len()];
    let center = [0.5 + 0.28 * (t * 0.7).sin(), 0.45 + 0.3 * (t * 0.45).cos()];
    json!({
        "background": { "type": "radial_gradient", "center": center, "radius": 0.9,
                        "stops": [ { "pos": 0, "color": a }, { "pos": 0.45, "color": format!("{b}60") },
                                   { "pos": 1, "color": "#05060a" } ] },
        "elements": [ caption(&format!("Built-in animation {}", index + 1)) ]
    })
}

fn empty_slot_layout(slot: u8) -> Value {
    json!({
        "background": { "type": "solid", "color": "#07080c" },
        "elements": [
            { "type": "text", "text": format!("Flash slot {} is empty", slot + 1), "pos": [0.5, 0.48], "size": 0.05,
              "color": "#ffffff70" },
            caption("Upload a wallpaper to fill it")
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel() -> (VirtualPanel, Arc<PreviewStore>) {
        let store = Arc::new(PreviewStore::default());
        (VirtualPanel::new(Arc::clone(&store)), store)
    }

    #[test]
    fn panel_draws_its_modes_into_the_preview() {
        let (mut p, store) = panel();
        assert!(store.frame().is_none());
        p.set_hw_monitor_slots(&[HwSlot::new("CPU TEMP", "45.3 °C"), HwSlot::new("A{B}", "{x}")])
            .unwrap();
        p.set_mode(&LcdMode::HardwareMonitor { layout: "triple".into(), theme: 2 }).unwrap();
        let f = store.frame().expect("a picture");
        assert_eq!((f.width(), f.height()), (WIDTH, HEIGHT));
        // Multi only exists in theme 3, as on the real panel.
        p.set_mode(&LcdMode::HardwareMonitor { layout: "multi".into(), theme: 1 }).unwrap();
        assert_eq!(p.mode(), Some(LcdMode::HardwareMonitor { layout: "multi".into(), theme: 3 }));
        let before = store.seq();
        p.set_mode(&LcdMode::BuiltinWallpaper { index: 5 }).unwrap();
        assert_ne!(store.seq(), before);
        p.set_mode(&LcdMode::Off).unwrap();
        assert!(store.frame().is_none(), "off shows nothing");
        assert!(p.set_mode(&LcdMode::Live).is_err());
        assert!(p.set_mode(&LcdMode::BuiltinWallpaper { index: 6 }).is_err());
        assert!(p.set_mode(&LcdMode::HardwareMonitor { layout: "quad".into(), theme: 1 }).is_err());
    }

    #[test]
    fn panel_keeps_flash_images_and_dims_with_brightness() {
        let (mut p, store) = panel();
        let image = Frame::solid(100, 50, [200, 100, 50]);
        p.write_image_to_flash(1, &image, FlashWriteConsent::from_user_action()).unwrap();
        assert_eq!(p.mode(), Some(LcdMode::FlashImage { slot: 1 }));
        let f = store.frame().unwrap();
        assert_eq!((f.width(), f.height()), (WIDTH, HEIGHT));
        assert_eq!(f.pixel(360, 640), Some([200, 100, 50]));
        p.set_brightness(50).unwrap();
        assert_eq!(store.frame().unwrap().pixel(360, 640), Some([100, 50, 25]));
        p.erase_flash_image(1, FlashWriteConsent::from_user_action()).unwrap();
        assert_eq!(p.mode(), Some(LcdMode::BuiltinWallpaper { index: 0 }));
        assert!(p.flash[1].is_none());
        assert!(p.write_image_to_flash(4, &image, FlashWriteConsent::from_user_action()).is_err());
    }

    #[test]
    fn panel_options_and_stop() {
        let (mut p, _) = panel();
        p.set_option("on_stop", &json!("Screen off")).unwrap();
        assert!(p.set_option("on_stop", &json!("Explode")).is_err());
        assert!(p.set_option("speed", &json!(1)).is_err());
        p.set_mode(&LcdMode::HardwareMonitor { layout: "single".into(), theme: 1 }).unwrap();
        p.stop().unwrap();
        assert_eq!(p.mode(), Some(LcdMode::Off));
    }

    #[test]
    fn aio_reports_plausible_readings() {
        let aio = virtual_aio();
        let r = aio.readings();
        let get = |n: &str| r.iter().find(|(k, _)| k == n).map(|(_, v)| *v).unwrap();
        assert!((25.0..40.0).contains(&get("aio.coolant_temp")));
        assert!(get("aio.pump_rpm") > 2000.0);
        assert_eq!(aio.info().id, AIO_ID);
        assert_eq!(aio.info().shape, LcdShape::Rectangle, "square, like the Galahad II LCD");
        assert_eq!((aio.info().width, aio.info().height), (480, 480));
        assert_eq!(super::super::default_preset(aio.info()).id, "square_gauges");
    }
}
