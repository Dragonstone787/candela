//! Thermalright digital coolers: the LED digit display of the Assassin X 120 R
//! Digital, Frozen Horizon Digital, Frozen Magic Digital, Peerless Assassin 120
//! Digital (Thermalright's names; that they are model ids 1 to 3 is presumed from
//! the sources' AX120 Digital, Frozen Horizon Pro and Frozen Magic Pro), RK120
//! Digital and AK120 Digital, and of the LC1, LC2, LF8, LF10, LF11, LF12, LF13, LF15,
//! LF25 and CZ1. All are USB HID `0416:8001`; the display tells its model in the
//! handshake.
//!
//! **Experimental**, untested on real hardware. Adapted from trcc-linux (MIT),
//! pa120-lite (MIT) and linux-thermalright-lcd-control (Apache-2.0): [`protocol`]
//! and [`layouts`] name the files, the NOTICE file of this crate has the licences.
//! The displays in [`maps`] are built from `docs/protocols/thermalright.md`. The
//! "Magic Qube", which answers with other first bytes, is not driven: its layout is
//! an open question there.
//!
//! The display shows numbers, not pictures, so it has no pixels (its size is
//! 0×0) and takes no live frames. It is still driven as a screen, with a built-in
//! hardware monitor, rather than as a lighting device: lighting devices get
//! colours and never sensor values, while a hardware monitor gets label/value
//! slots that the user fills with any signal and that the service updates every
//! second ([`crate::segment`] reads them). So which value it shows, in which unit,
//! and how often it changes are the user's to pick, with CPU temperature and
//! usage as the defaults.
//!
//! - Start: the handshake, then up to 1.2 s for the answer, whose model id picks
//!   the LED map ([`layouts::Panel`]). The display may answer only once after it
//!   gets power, so an answer is remembered while the service runs, and the map
//!   can be chosen under the driver options. Until it is known, nothing but the
//!   handshake is sent.
//! - Values: each slot update sends the LED colours, and so does a change of
//!   brightness or of an option, at least 156 ms apart (TRCC's tick). After a
//!   second without one the colours go out again, as TRCC and pa120-lite keep
//!   sending while they run: the sources don't say what the display does when
//!   nothing comes.
//! - Off: all LEDs dark, sent again every second. When Candela stops while the
//!   display shows values, it turns all LEDs off, as trcc-linux does when it exits.
//! - Nothing is stored on the display: the protocol has no such command, and
//!   [`protocol::check`] lets only the handshake and LED colours out.

pub mod layouts;
pub mod maps;
pub mod protocol;
#[cfg(test)]
mod tests;

use super::SupportedLcd;
use crate::clock::{Clock, SystemClock};
use crate::device::{
    HwMonitorCaps, HwMonitorLayout, HwSlot, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape,
    truncate_utf8,
};
use crate::segment::{self, Cycle, Reading};
use crate::transport::hid::{HidapiIo, physical_key};
use crate::transport::{HidIo, stable_tail};
use candela_core::{DeviceError, DeviceOption, DeviceResult, Rgb};
use hidapi::HidApi;
use layouts::{Paint, Panel};
use maps::Map;
use protocol::{HEADER_LEN, Identity, REPORT_LEN};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "thermalright_digital";

const HOLDERS: &str = "Thermalright's TRCC may hold the display; quit it and retry";

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedLcd] = &[SupportedLcd {
    driver: DRIVER,
    vendor: "Thermalright",
    name: "Digital cooler display",
    vid: 0x0416,
    pid: 0x8001,
    hid_interface: None,
    usb_bulk: false,
    experimental: true,
}];

/// pa120-lite opens the interface on this usage page when the display lists several.
const VENDOR_USAGE_PAGE: u16 = 0xFF00;
/// The one theme: the display has no themes, the hardware-monitor model wants one.
const THEME: u8 = 1;
/// Longest label and value kept: the display shows a number, so this only bounds
/// what the website shows.
const TEXT_MAX: usize = 24;
/// TRCC updates the display every 156 ms (a 15 ms timer divided by 10).
const MIN_GAP: Duration = Duration::from_millis(156);
const MAX_UPDATE_HZ: f32 = 6.0;
/// The colours go out again after this long without an update.
const REFRESH: Duration = Duration::from_secs(1);
/// TRCC's default brightness.
const DEFAULT_BRIGHTNESS: u8 = 65;
/// trcc-linux shows each value 2 s when it shows them in turn.
const DEFAULT_SECONDS: u32 = 2;
const DEFAULT_COLOUR: Rgb = Rgb::WHITE;
/// Other input reports read while waiting for the answer, at most.
const MAX_STALE_READS: usize = 64;

const FROM_DISPLAY: &str = "As the display says";
const LEDS_30: &str = "30 LEDs: Assassin X 120 R Digital, Frozen Horizon Digital, Frozen Magic Digital";
/// What [`LEDS_30`] was called up to 0.1.19-beta.24, as saved settings have it.
const LEDS_30_BEFORE: &str = "30 LEDs: AX120 Digital, Frozen Horizon Pro, Frozen Magic Pro";
const LEDS_84: &str = "84 LEDs: Peerless Assassin 120 Digital";

/// What a display's LED layout is called among the options.
fn panel_name(panel: Panel) -> &'static str {
    match panel {
        Panel::Leds30 => LEDS_30,
        Panel::Leds84 => LEDS_84,
        Panel::Other(map) => match map {
            Map::Ak120 => "64 LEDs: AK120 Digital",
            Map::Lc1 => "31 LEDs: LC1",
            Map::Lc2 => "63 LEDs: LC2 (clock)",
            Map::Lf8 => "93 LEDs: LF8",
            Map::Lf10 => "146 LEDs: LF10",
            Map::Lf11 => "38 LEDs: LF11",
            Map::Lf12 => "141 LEDs: LF12",
            Map::Lf13 => "62 LEDs: LF13",
            Map::Lf15 => "146 LEDs: LF15",
            Map::Lf25 => "170 LEDs: LF25",
            Map::Cz1 => "66 LEDs: CZ1",
        },
    }
}

/// Every layout, in the order the options list them.
fn panels() -> impl Iterator<Item = Panel> {
    [Panel::Leds30, Panel::Leds84]
        .into_iter()
        .chain(Map::ALL.map(Panel::Other))
}

const BY_VALUE: &str = "By value";
const ONE_COLOUR: &str = "One colour";

/// Model ids displays answered with in this run of the service, by screen id:
/// a display may answer the handshake only once after it gets power.
static MODELS: Mutex<Vec<(String, u8)>> = Mutex::new(Vec::new());

fn remembered(id: &str) -> Option<u8> {
    let models = MODELS.lock().unwrap_or_else(|e| e.into_inner());
    models.iter().find(|(i, _)| i == id).map(|(_, m)| *m)
}

fn remember(id: &str, model: u8) {
    let mut models = MODELS.lock().unwrap_or_else(|e| e.into_inner());
    models.retain(|(i, _)| i != id);
    models.push((id.to_string(), model));
}

/// The hardware-monitor layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    /// One number: up to four values, one after the other.
    Cycle,
    /// One number: one value.
    Single,
    /// 84 LEDs: CPU and GPU temperature and usage at once.
    CpuGpu,
    /// Several values of one processor at once: CPU and GPU in turn.
    Processors,
    /// The same, always one processor.
    Processor,
    /// LF10: CPU and GPU temperature at once.
    Temperatures,
    /// LC2: the time and the date.
    Clock,
    /// LF13: one value as the colour of all LEDs.
    Colour,
}

impl View {
    fn of(panel: Option<Panel>) -> &'static [View] {
        match panel {
            Some(Panel::Leds84) => &[View::CpuGpu],
            Some(Panel::Leds30) | None => &[View::Cycle, View::Single],
            Some(Panel::Other(map)) => match map {
                Map::Lc1 | Map::Lf11 | Map::Cz1 => &[View::Cycle, View::Single],
                Map::Ak120 | Map::Lf8 | Map::Lf12 | Map::Lf15 | Map::Lf25 => {
                    &[View::Processors, View::Processor]
                }
                Map::Lf10 => &[View::Temperatures],
                Map::Lc2 => &[View::Clock],
                Map::Lf13 => &[View::Colour],
            },
        }
    }

    fn id(self) -> &'static str {
        match self {
            View::Cycle => "cycle",
            View::Single => "single",
            View::CpuGpu => "cpu_gpu",
            View::Processors => "processors",
            View::Processor => "processor",
            View::Temperatures => "temperatures",
            View::Clock => "clock",
            View::Colour => "colour",
        }
    }

    fn name(self) -> &'static str {
        match self {
            View::Cycle => "Values in turn",
            View::Single => "One value",
            View::CpuGpu => "CPU and GPU",
            View::Processors => "CPU and GPU in turn",
            View::Processor => "One processor",
            View::Temperatures => "CPU and GPU temperature",
            View::Clock => "Clock",
            View::Colour => "Colour by value",
        }
    }

    /// How many slots `panel` shows at once in this layout.
    fn at_once(self, panel: Option<Panel>) -> usize {
        match self {
            View::Cycle | View::Single | View::Colour => 1,
            View::CpuGpu => 4,
            View::Processors | View::Processor => match panel {
                Some(Panel::Other(Map::Ak120)) => 3,
                _ => 4,
            },
            View::Temperatures | View::Clock => 2,
        }
    }

    fn slots(self, panel: Option<Panel>) -> usize {
        let turns = match self {
            View::Cycle => 4,
            View::Processors => 2,
            _ => 1,
        };
        turns * self.at_once(panel)
    }

    /// The values a layout starts with (templates for the service to fill in).
    fn default_slots(self, panel: Option<Panel>) -> Vec<HwSlot> {
        let cpu_temp = HwSlot::new("CPU", "{cpu.temp:0} °C");
        let cpu_load = HwSlot::new("CPU", "{cpu.load:0} %");
        let processor = |label: &str, name: &str| {
            let slot = |what: &str, unit: &str| {
                HwSlot::new(label, format!("{{{name}.{what}:0}} {unit}"))
            };
            let mut list = vec![
                slot("temp", "°C"),
                slot("power", "W"),
                slot("clock", "MHz"),
                slot("load", "%"),
            ];
            if View::Processor.at_once(panel) == 3 {
                list.remove(2);
            }
            list
        };
        match self {
            // The LC1 has no mark for a usage.
            View::Cycle if panel == Some(Panel::Other(Map::Lc1)) => vec![cpu_temp],
            View::Cycle => vec![cpu_temp, cpu_load],
            View::Processors => [processor("CPU", "cpu"), processor("GPU", "gpu")].concat(),
            View::Processor => processor("CPU", "cpu"),
            View::Temperatures => vec![cpu_temp, HwSlot::new("GPU", "{gpu.temp:0} °C")],
            View::Clock => vec![
                HwSlot::new("TIME", "{time}"),
                HwSlot::new("DATE", "{date}"),
            ],
            View::Colour => vec![cpu_temp],
            View::Single => vec![cpu_temp],
            View::CpuGpu => vec![
                cpu_temp,
                cpu_load,
                HwSlot::new("GPU", "{gpu.temp:0} °C"),
                HwSlot::new("GPU", "{gpu.load:0} %"),
            ],
        }
    }
}

/// An open digital display.
pub struct ThermalrightDigital {
    info: LcdInfo,
    hid: Box<dyn HidIo>,
    clock: Arc<dyn Clock>,
    /// The model id the display answered with, now or earlier in this run.
    model: Option<u8>,
    /// The LED map chosen under the driver options, over the model's.
    chosen: Option<Panel>,
    started: bool,
    mode: Option<LcdMode>,
    view: View,
    slots: Vec<HwSlot>,
    brightness: u8,
    paint: Paint,
    seconds_each: u32,
    cycle: Cycle,
    sent_at: Option<Instant>,
}

impl ThermalrightDigital {
    /// Builds a driver over any HID transport (tests use [`crate::transport::mock`]).
    pub fn new(info: LcdInfo, hid: Box<dyn HidIo>, clock: Arc<dyn Clock>) -> Self {
        let model = remembered(&info.id);
        let mut d = Self {
            info,
            hid,
            clock,
            model,
            chosen: None,
            started: false,
            mode: None,
            view: View::Cycle,
            slots: Vec::new(),
            brightness: DEFAULT_BRIGHTNESS,
            paint: Paint {
                by_value: true,
                colour: DEFAULT_COLOUR,
            },
            seconds_each: DEFAULT_SECONDS,
            cycle: Cycle::default(),
            sent_at: None,
        };
        d.name_after_model();
        d
    }

    /// The LED map in use, if known.
    fn panel(&self) -> Option<Panel> {
        self.chosen.or_else(|| self.model.and_then(Panel::of_model))
    }

    fn name_after_model(&mut self) {
        if let Some(name) = self.model.and_then(protocol::model_name) {
            self.info.name = name.to_string();
        }
    }

    /// The only way anything reaches the display: at TRCC's pace, and only what
    /// the allow-list ([`protocol::check`]) lets through.
    fn send(&mut self, message: &[u8]) -> DeviceResult<()> {
        if let Some(t) = self.sent_at {
            let wait = MIN_GAP.saturating_sub(self.clock.now().saturating_duration_since(t));
            if !wait.is_zero() {
                self.clock.sleep(wait);
            }
        }
        protocol::check(message, self.panel().map(Panel::leds)).map_err(|why| {
            DeviceError::Protocol(format!(
                "refusing to send {:02x?}: {why}",
                &message[..message.len().min(HEADER_LEN)]
            ))
        })?;
        for report in protocol::reports(message) {
            self.hid.write(&report)?;
        }
        self.sent_at = Some(self.clock.now());
        Ok(())
    }

    /// Reads input reports until the answer to the handshake, for at most
    /// [`protocol::ANSWER_WAIT`]; other reports are skipped.
    fn wait_for_answer(&mut self) -> DeviceResult<Option<Identity>> {
        let deadline = self.clock.now() + protocol::ANSWER_WAIT;
        let mut buf = [0u8; REPORT_LEN + 1];
        for _ in 0..MAX_STALE_READS {
            let left = deadline.saturating_duration_since(self.clock.now());
            if left.is_zero() {
                break;
            }
            match self.hid.read(&mut buf, left) {
                Ok(n) => {
                    if let Some(id) = protocol::parse_answer(&buf[..n]) {
                        return Ok(Some(id));
                    }
                }
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    /// The LED colours of what the display shows now, if it shows anything.
    fn colours(&mut self) -> Option<Vec<Rgb>> {
        let panel = self.panel()?;
        match self.mode {
            Some(LcdMode::Off) => Some(vec![Rgb::BLACK; panel.leds()]),
            Some(LcdMode::HardwareMonitor { .. }) if !self.slots.is_empty() => {
                Some(self.draw(panel))
            }
            _ => None,
        }
    }

    fn draw(&mut self, panel: Panel) -> Vec<Rgb> {
        let now = self.clock.now();
        let slots = &self.slots[..self.slots.len().min(self.view.slots(Some(panel)))];
        // What shows at once, of those with anything filled in.
        let filled: Vec<&[HwSlot]> = slots
            .chunks(self.view.at_once(Some(panel)))
            .filter(|group| !group.iter().all(segment::is_blank))
            .collect();
        let shown: Vec<Option<HwSlot>> = if filled.is_empty() {
            Vec::new()
        } else {
            let each = Duration::from_secs(u64::from(self.seconds_each));
            filled[self.cycle.pick(filled.len(), each, now)]
                .iter()
                .map(|s| (!segment::is_blank(s)).then(|| s.clone()))
                .collect()
        };
        let reading = |i: usize| {
            let slot = shown.get(i).and_then(Option::as_ref);
            slot.map(Reading::from_slot)
        };
        match panel {
            Panel::Leds30 => layouts::draw_30(reading(0).as_ref(), &self.paint),
            Panel::Leds84 => layouts::draw_84(&[0, 1, 2, 3].map(reading), &self.paint),
            Panel::Other(map) => map.draw(&shown, &self.paint),
        }
    }

    /// Sends what the display shows now (nothing before `start`).
    fn show(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        match self.colours() {
            Some(colours) => self.send(&protocol::leds(&colours, self.brightness)),
            None => Ok(()),
        }
    }

    fn note_for_panel(&self) -> String {
        match self.panel() {
            Some(Panel::Leds30) => {
                "A three-digit display. A label starting with CPU or GPU lights \
                that mark; the value shows as a whole number up to 999, and °C, °F or % after it \
                lights that mark. Values in turn shows each filled-in slot for the time set under \
                Driver options."
                    .into()
            }
            Some(Panel::Leds84) => "Four fields: slot 1 is the CPU temperature, 2 the CPU usage \
                (up to 199), 3 the GPU temperature and 4 the GPU usage. Values show as whole \
                numbers; °C or °F after a temperature and % after a usage light their marks."
                .into(),
            Some(Panel::Other(map)) => match map {
                Map::Ak120 => "Each processor has three slots: temperature, power and usage (up \
                    to 199). The first one's label, CPU or GPU, lights its mark."
                    .into(),
                Map::Lf8 | Map::Lf12 | Map::Lf15 | Map::Lf25 => "Each processor has four slots: \
                    temperature, power, clock speed and usage (up to 199). The first one's label, \
                    CPU or GPU, lights its mark."
                    .into(),
                Map::Lf10 => "Slot 1 is the CPU temperature, slot 2 the GPU temperature.".into(),
                Map::Lc1 => "A four-digit display. °C, °F, MHz or GB after the value lights its \
                    mark."
                    .into(),
                Map::Lf11 => "A five-digit display. °C, °F, % or MB/s after the value lights its \
                    mark."
                    .into(),
                Map::Cz1 => "A two-digit display, up to 99. A label starting with CPU or GPU and \
                    °C, °F or % after the value light the mark."
                    .into(),
                Map::Lc2 => "A clock: slot 1 is the time (21:05), slot 2 the date (Wed 16 Dec)."
                    .into(),
                Map::Lf13 => "No digits: all LEDs take the colour of the value in slot 1.".into(),
            },
            None => match self.model {
                Some(m) => format!(
                    "This display ({}, model {m}) has an LED layout Candela doesn't know, so it \
                     shows nothing. If it is one of those listed under Driver options, choose it \
                     there.",
                    protocol::model_name(m).unwrap_or("an unknown model")
                ),
                None => "The display hasn't said which model it is (it may answer only once \
                         after it gets power), so it shows nothing yet: choose its LED layout \
                         under Driver options."
                    .into(),
            },
        }
    }
}

impl LcdDevice for ThermalrightDigital {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        let panel = self.panel();
        let layouts = View::of(panel)
            .iter()
            .map(|v| HwMonitorLayout {
                id: v.id().into(),
                name: v.name().into(),
                slots: v.slots(panel) as u8,
                themes: Vec::new(),
                default_slots: v.default_slots(panel),
            })
            .collect();
        LcdCapabilities {
            hw_monitor: Some(HwMonitorCaps {
                layouts,
                themes: vec![THEME],
                label_max_bytes: TEXT_MAX,
                value_max_bytes: TEXT_MAX,
                max_update_hz: MAX_UPDATE_HZ,
            }),
            can_turn_off: true,
            brightness: true,
            keepalive_ms: Some(REFRESH.as_millis() as u32),
            notes: vec![
                "Experimental: not yet tested on real hardware.".into(),
                self.note_for_panel(),
                "On Windows, quit Thermalright's TRCC first: it holds the display.".into(),
            ],
            ..Default::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.send(&protocol::handshake())?;
        match self.wait_for_answer()? {
            Some(id) => {
                tracing::info!(
                    "{}: model {} ({}), sub {:#04x}{}",
                    self.info.name,
                    id.model,
                    protocol::model_name(id.model).unwrap_or("unknown"),
                    id.sub,
                    id.serial
                        .as_deref()
                        .map(|s| format!(", serial {s}"))
                        .unwrap_or_default()
                );
                self.model = Some(id.model);
                remember(&self.info.id, id.model);
            }
            None if self.model.is_some() => {
                tracing::debug!(
                    "{}: no answer to the handshake; it answered earlier",
                    self.info.name
                )
            }
            None => tracing::info!(
                "{}: no answer to the handshake (it may answer only once after it gets power)",
                self.info.name
            ),
        }
        self.name_after_model();
        self.started = true;
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        let percent = percent.min(100);
        if percent == self.brightness {
            return Ok(());
        }
        self.brightness = percent;
        if matches!(self.mode, Some(LcdMode::HardwareMonitor { .. })) {
            self.show()?;
        }
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        match mode {
            LcdMode::HardwareMonitor { layout, theme } => {
                let view = View::of(self.panel())
                    .iter()
                    .copied()
                    .find(|v| v.id() == layout)
                    .ok_or_else(|| {
                        DeviceError::Unsupported(format!("hardware-monitor layout {layout:?}"))
                    })?;
                if *theme != THEME {
                    return Err(DeviceError::Unsupported(format!("theme {theme}")));
                }
                self.view = view;
                self.cycle.reset();
            }
            LcdMode::Off => {}
            LcdMode::Live => {
                return Err(DeviceError::Unsupported(
                    "a digit display shows values, not pictures".into(),
                ));
            }
            other => return Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        }
        self.mode = Some(mode.clone());
        self.show()
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn set_hw_monitor_slots(&mut self, slots: &[HwSlot]) -> DeviceResult<()> {
        self.slots = slots
            .iter()
            .map(|s| {
                HwSlot::new(
                    truncate_utf8(&s.label, TEXT_MAX),
                    truncate_utf8(&s.value, TEXT_MAX),
                )
            })
            .collect();
        self.show()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        let now = self.clock.now();
        if self
            .sent_at
            .is_some_and(|t| now.saturating_duration_since(t) < REFRESH)
        {
            return Ok(());
        }
        self.show()
    }

    fn options(&self) -> Vec<DeviceOption> {
        let model = self.chosen.map_or(FROM_DISPLAY, panel_name);
        let models: Vec<&str> = std::iter::once(FROM_DISPLAY)
            .chain(panels().map(panel_name))
            .collect();
        vec![
            DeviceOption::choice(
                "model",
                "LED layout",
                "Which LEDs the display has. It tells Candela when Candela starts, but may answer \
                 only once after it gets power: choose here if the display stays dark.",
                &models,
                model,
                FROM_DISPLAY,
            ),
            DeviceOption::choice(
                "color_mode",
                "Colours",
                "By value: each value in the colour of its level, from cyan below 30 °C (or %) \
                 through green, yellow and orange to red from 90. One colour: everything in the \
                 colour below.",
                &[BY_VALUE, ONE_COLOUR],
                if self.paint.by_value {
                    BY_VALUE
                } else {
                    ONE_COLOUR
                },
                BY_VALUE,
            ),
            DeviceOption::color(
                "color",
                "Colour",
                "The colour of everything with One colour, and of values in other units than \
                 °C, °F and % with By value.",
                self.paint.colour,
                DEFAULT_COLOUR,
            ),
            DeviceOption::number(
                "seconds_each",
                "Time per value",
                "How long each value or processor shows in a layout that takes turns.",
                (1.0, 60.0, 1.0),
                "s",
                f64::from(self.seconds_each),
                f64::from(DEFAULT_SECONDS),
            ),
        ]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let opt = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let renamed = serde_json::Value::from(LEDS_30);
        let before = key == "model" && value.as_str() == Some(LEDS_30_BEFORE);
        let v = opt.check(if before { &renamed } else { value })?;
        match key {
            "model" => {
                let chosen = panels().find(|p| Some(panel_name(*p)) == v.as_str());
                if chosen == self.chosen {
                    return Ok(());
                }
                self.chosen = chosen;
                // Another map has other layouts: keep showing values until the
                // service picks one of them.
                let views = View::of(self.panel());
                if !views.contains(&self.view) {
                    self.view = views[0];
                }
                self.cycle.reset();
            }
            "color_mode" => self.paint.by_value = v.as_str() == Some(BY_VALUE),
            "color" => {
                self.paint.colour = v.as_str().and_then(Rgb::from_hex).unwrap_or(DEFAULT_COLOUR)
            }
            "seconds_each" => {
                self.seconds_each = v.as_f64().map_or(DEFAULT_SECONDS, |s| s.round() as u32)
            }
            _ => unreachable!("checked above"),
        }
        self.show()
    }

    fn stop(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        let showing = self.mode.as_ref().is_some_and(LcdMode::needs_host);
        let r = match self.panel() {
            Some(panel) if showing => {
                self.send(&protocol::leds(&vec![Rgb::BLACK; panel.leds()], 0))
            }
            _ => Ok(()),
        };
        self.started = false;
        r
    }
}

/// Opens a matched display: the interface on the vendor usage page when the
/// display lists several (as pa120-lite does), else the matched one.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let unit = physical_key(info);
    let info = api
        .device_list()
        .find(|d| {
            (d.vendor_id(), d.product_id()) == (entry.vid, entry.pid)
                && d.usage_page() == VENDOR_USAGE_PAGE
                && physical_key(d) == unit
        })
        .unwrap_or(info);
    let hid = HidapiIo::open(api, info, HOLDERS)?;
    let serial = info.serial_number().map(str::to_string);
    let location = info.path().to_string_lossy().into_owned();
    let release = info.release_number();
    let lcd_info = LcdInfo {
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
        firmware: (release != 0).then(|| format!("{release:04x}")),
        width: 0,
        height: 0,
        shape: LcdShape::Rectangle,
    };
    Ok(Box::new(ThermalrightDigital::new(
        lcd_info,
        Box::new(hid),
        Arc::new(SystemClock),
    )))
}
