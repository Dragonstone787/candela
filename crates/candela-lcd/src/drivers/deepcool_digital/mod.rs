//! DeepCool's digital status displays: the readouts DeepCool builds into its
//! "Digital" coolers and cases, which show numbers the computer sends over USB.
//! The seven-segment displays of the AK400, AK500, AK500S and AK620 Digital (and
//! SE, the Nebula AK400 Digital SE too), the AG Digital, the LS520 and LS720 SE Digital, the LD240 and LD360, the
//! AK400, AK500 and AK620 Digital Pro, the LQ240 and LQ360, the ASSASSIN IV VC
//! VISION, the AK400, AK500 and AK620 G2 and the AK700 Digital Nyx, and the CH170,
//! CH270, CH360, CH560, CH690 and MORPHEUS cases; the CH510 Mesh Digital's line of
//! text; the LP240 and LP360's 14 × 14 dots.
//!
//! **Experimental**: written from `docs/protocols/deepcool-digital.md` only (a
//! clean-room description; section numbers below are its own) and verified on
//! mocks only. Every device is experimental, and nothing is ever saved on one.
//!
//! - **What it shows.** Each display is a built-in hardware monitor
//!   ([`crate::device::HwMonitorCaps`]): every variant of section 4 is a layout
//!   whose slots are the values its message carries ([`slots`]), with defaults
//!   for the CPU (the GPU for its own displays). The user picks each slot's sensor
//!   in the service, and temperatures in °C or °F ([`slots::Settings`]): Candela
//!   converts, the display shows the number it gets. One message about once a
//!   second (sections 7.3, 7.4 and 8): the service hands the slots over every
//!   second, and this driver never writes twice within [`MIN_GAP`].
//! - **Messages** ([`messages`]): only those of section 6, in the form of the
//!   display's own variant. [`gate`] checks every message against that form right
//!   before the only write ([`Port::send`]), so nothing of section 11 can go out:
//!   no start message, no display test, no case page 00 or 01, no `S` text, no
//!   fan command of the G2 coolers, no display-off page, never reports 2 to 5 of
//!   the descriptor.
//! - **Open** (7.1, [`models`]): the ids of section 2.1, where the system reports
//!   it only the collection with usage page FF00 and usage 01 (or usage page 00FF,
//!   as the descriptor published in 2.2 reads: [`models::USAGE_PAGES`]). On the variant-A
//!   ids (3633:0001 to 0004, 0006, 003B and 003F) the report descriptor, read item by item
//!   with Candela's reader, decides A or A-SE as section 2.2 says: a Report ID
//!   item 10 means A, none at all A-SE, other report ids leave the unit closed.
//!   34D3:1100, a chip maker's id, is taken for a CH510 Mesh Digital only with the
//!   product string `FMD FT072 IAP`, exactly, and gets nothing but its text line
//!   (4.10). Nothing is read from any display.
//! - **Left out:** 2E3C:4382, a second CH560 Digital id: another chip maker's id with no product string to check it by. Never
//!   opened (2.4): the MYSTIQUE (3633:0009), the LM series (0026), the SPARTACUS
//!   display (0027) and controller (002D, which looks like a framed display on the
//!   wire but drives a pump, fans and LEDs), and every DeepCool id not in 2.1.
//! - **No start messages** (section 11): the project lead's decision for this
//!   version, as the description recommends. **Known risk** (question 1 of section
//!   14): every other source sends the A displays, the C cases and the LD a start
//!   message first, so nobody knows whether they show values without one. If such
//!   a display stays dark, or shows only its logo, while Candela runs, a tester's
//!   report settles it.
//! - **Stop** (7.5): sends nothing and closes the handle; no message hands a
//!   display back. The display then falls back to its logo or goes dark (7.7).
//! - **Lighting:** none on this link (section 9): the coolers' and cases' LEDs have
//!   their own ARGB lead, so these devices get no lighting entry in Candela.
//! - **Unplugging and sleep** (7.6): a failed write closes the handle and reports
//!   the display disconnected. The service opens it again (7.1) at once, then after
//!   30 s and 60 s, and then gives up and says so: repeated failures are reported,
//!   not retried silently forever.

mod dots;
mod gate;
mod messages;
mod models;
mod slots;
#[cfg(test)]
mod tests;

use super::SupportedLcd;
use crate::clock::{Clock, SystemClock};
use crate::device::{
    HwMonitorCaps, HwSlot, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape,
};
use crate::segment::Cycle;
use crate::transport::HidIo;
use crate::transport::hid::{HidapiIo, open_error, stable_id};
use candela_core::{DeviceError, DeviceOption, DeviceResult};
use candela_drivers::hid_util;
use gate::Gate;
use hidapi::HidApi;
use messages::TempUnit;
use models::{Form, Variant};
/// The DeepCool ids this driver never opens, for the device rules' checks.
pub use models::NEVER_OPENED;
use slots::{Layout, Settings};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "deepcool_digital";
/// The vendor every entry names.
pub const VENDOR: &str = "DeepCool";

const HOLDERS: &str =
    "DeepCool's own app (DeepCool Digital or DeepCreative) may hold the display; quit it and retry";

/// Devices handled by this driver: section 2.1.
pub const SUPPORTED: &[SupportedLcd] = &models::ENTRIES;

/// Writes are at least this far apart whatever the caller does: the displays take
/// new values at most about once a second, and faster brings nothing (section 8).
pub const MIN_GAP: Duration = Duration::from_millis(500);
/// The one theme number the layouts take (the displays have no themes).
const THEME: u8 = 1;
const LABEL_MAX: usize = 32;
const VALUE_MAX: usize = 32;
/// The choices of the temperature-unit option.
const UNITS: [&str; 2] = ["°C", "°F"];

/// Whether detection may open this HID collection (section 7.1, [`models::admit`]).
pub fn admits(info: &hidapi::DeviceInfo) -> bool {
    match models::admit(
        info.vendor_id(),
        info.product_id(),
        info.usage_page(),
        info.usage(),
        info.product_string(),
    ) {
        Ok(_) => true,
        Err(why) => {
            tracing::debug!("{}: not opened: {why}", info.path().to_string_lossy());
            false
        }
    }
}

/// Why a message didn't go out.
enum Failure {
    /// The gate refused it: nothing was written.
    Refused(String),
    /// The write failed.
    Write(DeviceError),
}

/// The open handle and its gate.
struct Port {
    io: Box<dyn HidIo>,
    gate: Gate,
}

impl Port {
    /// The only place this driver writes: every message passes the gate first.
    fn send(&mut self, msg: &[u8]) -> Result<(), Failure> {
        self.gate.check(msg).map_err(Failure::Refused)?;
        self.io.write(msg).map_err(Failure::Write)
    }
}

/// One open display.
pub struct DeepcoolDigital {
    info: LcdInfo,
    form: Form,
    /// `None` once stopped or after a failed write: the handle is closed.
    port: Option<Port>,
    clock: Arc<dyn Clock>,
    mode: Option<LcdMode>,
    /// The layout shown, once the hardware monitor is on.
    layout: Option<Layout>,
    slots: Vec<HwSlot>,
    settings: Settings,
    /// Values and pages taking turns: the first display's, the second's (C).
    turns: [Cycle; 2],
    last_write: Option<Instant>,
}

impl DeepcoolDigital {
    fn new(info: LcdInfo, form: Form, io: Box<dyn HidIo>, clock: Arc<dyn Clock>) -> Self {
        Self {
            info,
            form,
            port: Some(Port {
                io,
                gate: Gate::new(form),
            }),
            clock,
            mode: None,
            layout: None,
            slots: Vec::new(),
            settings: Settings::default(),
            turns: Default::default(),
            last_write: None,
        }
    }

    /// Whether the display has an alarm byte (A, A-SE, G).
    fn has_alarm(&self) -> bool {
        matches!(self.form.variant, Variant::A | Variant::ASe | Variant::G)
    }

    /// Whether the display shows °F (every one but G, which has no °F sign).
    fn has_fahrenheit(&self) -> bool {
        self.form.variant != Variant::G
    }

    /// Sends the message for the current slots, unless the hardware monitor isn't
    /// on yet or the last write was less than [`MIN_GAP`] ago (the next call
    /// carries the latest values).
    fn update(&mut self) -> DeviceResult<()> {
        let Some(layout) = self.layout else {
            return Ok(());
        };
        let now = self.clock.now();
        if self
            .last_write
            .is_some_and(|t| now.saturating_duration_since(t) < MIN_GAP)
        {
            return Ok(());
        }
        let Some(msg) = slots::message(
            layout,
            &self.form,
            &self.slots,
            &self.settings,
            &mut self.turns,
            now,
        ) else {
            return Ok(());
        };
        self.send(&msg)?;
        self.last_write = Some(now);
        Ok(())
    }

    fn send(&mut self, msg: &[u8]) -> DeviceResult<()> {
        let Some(port) = self.port.as_mut() else {
            return Err(DeviceError::Disconnected);
        };
        match port.send(msg) {
            Ok(()) => Ok(()),
            Err(Failure::Refused(why)) => {
                tracing::error!("{}: {why}", self.info.name);
                Err(DeviceError::Protocol(why))
            }
            Err(Failure::Write(e)) => {
                // A failed write means the display is gone or its connection is
                // bad (sections 5 and 7.6): close the handle, and let the service
                // open it again.
                tracing::warn!(
                    "{}: a write failed ({e}); closing it until it is found again",
                    self.info.name
                );
                self.port = None;
                Err(DeviceError::Disconnected)
            }
        }
    }
}

impl LcdDevice for DeepcoolDigital {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        let v = self.form.variant;
        let mut notes = vec![
            "Experimental: not yet tested on real hardware.".to_string(),
            "Shows the values of its slots about once a second; nothing is saved on the \
             display. When Candela stops, it goes back to its logo or dark."
                .to_string(),
        ];
        if matches!(v, Variant::A | Variant::ASe | Variant::C | Variant::L) {
            notes.push(
                "Candela sends this display no start message. If it stays dark or shows \
                 only its logo while Candela runs, please report it."
                    .into(),
            );
        }
        notes.push(
            match v {
                Variant::A | Variant::ASe if self.form.watts => {
                    "The digits show a temperature or a power in watts, alone or in turn \
                     with a second slot; the bar follows the bar slot's load."
                }
                Variant::A | Variant::ASe => {
                    "The digits show a temperature or a load, alone or in turn with a \
                     second slot; the bar follows the bar slot's load."
                }
                Variant::G => {
                    "Two digits and no °F sign: temperatures in °C, values above 99 shown \
                     as 99."
                }
                Variant::C => {
                    "The first three slots go to the case's first display (the CPU's), \
                     the next three to the second (the GPU's)."
                }
                Variant::L | Variant::P | Variant::Q => {
                    "The display warns by itself from the temperature it is sent."
                }
                Variant::H => {
                    "Pick the CPU, GPU or power-supply layout: the case shows that page. \
                     Candela has no power-supply sensors of its own."
                }
                Variant::M => "Two numbers drawn in dots, in Candela's own digits.",
                Variant::T => "The bar shows a load, the three digits a temperature.",
            }
            .into(),
        );
        notes.push(
            "No lighting here: the LEDs have their own ARGB lead, for a motherboard header \
             or a hub."
                .into(),
        );
        notes.push("On Windows, DeepCool's own app may hold the display.".into());
        LcdCapabilities {
            live: None,
            hw_monitor: Some(HwMonitorCaps {
                layouts: slots::layouts(&self.form),
                themes: vec![THEME],
                label_max_bytes: LABEL_MAX,
                value_max_bytes: VALUE_MAX,
                max_update_hz: 1.0,
            }),
            builtin_wallpapers: 0,
            builtin_animations: 0,
            flash_images: None,
            can_turn_off: false,
            has_device_mode: false,
            brightness: false,
            stops_readings: false,
            keepalive_ms: None,
            notes,
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        // Nothing goes out before the first value message (7.2, section 11). A
        // display that was stopped has its handle closed: it must be opened again.
        if self.port.is_none() {
            return Err(DeviceError::Disconnected);
        }
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        if self.port.is_none() {
            return Err(DeviceError::Disconnected);
        }
        let LcdMode::HardwareMonitor { layout, theme } = mode else {
            return Err(DeviceError::Unsupported(format!(
                "mode {mode:?}: these displays only show values"
            )));
        };
        let l = Layout::from_id(self.form.variant, layout).ok_or_else(|| {
            DeviceError::Unsupported(format!("hardware-monitor layout {layout:?}"))
        })?;
        if *theme != THEME {
            return Err(DeviceError::Unsupported(format!("theme {theme}")));
        }
        if self.layout != Some(l) {
            self.turns = Default::default();
        }
        self.layout = Some(l);
        self.mode = Some(LcdMode::HardwareMonitor {
            layout: l.id().into(),
            theme: THEME,
        });
        self.update()
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn set_hw_monitor_slots(&mut self, slots: &[HwSlot]) -> DeviceResult<()> {
        self.slots = slots
            .iter()
            .map(|s| {
                HwSlot::new(
                    crate::device::truncate_utf8(&s.label, LABEL_MAX),
                    crate::device::truncate_utf8(&s.value, VALUE_MAX),
                )
            })
            .collect();
        self.update()
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut out = Vec::new();
        if self.has_fahrenheit() {
            let unit = match self.settings.unit {
                TempUnit::Celsius => UNITS[0],
                TempUnit::Fahrenheit => UNITS[1],
            };
            out.push(DeviceOption::choice(
                "temperature_unit",
                "Temperature unit",
                "The unit the display shows temperatures in. Candela converts them; the \
                 display shows the number it gets and lights the matching sign.",
                &UNITS,
                unit,
                UNITS[0],
            ));
        }
        if self.has_alarm() {
            out.push(DeviceOption::boolean(
                "alarm",
                "Alarm",
                "Let the display warn when the alarm slot's temperature reaches the alarm \
                 temperature, as DeepCool's own app does.",
                self.settings.alarm,
                true,
            ));
            out.push(DeviceOption::number(
                "alarm_at",
                "Alarm temperature",
                "The temperature that sets the alarm: 90 °C (194 °F) by default, as in \
                 DeepCool's own app.",
                (50.0, 100.0, 1.0),
                "°C",
                f64::from(self.settings.alarm_at),
                f64::from(slots::DEFAULT_ALARM_AT),
            ));
        }
        out
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let opt = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let v = opt.check(value)?;
        match key {
            "temperature_unit" => {
                self.settings.unit = if v.as_str() == Some(UNITS[1]) {
                    TempUnit::Fahrenheit
                } else {
                    TempUnit::Celsius
                };
            }
            "alarm" => self.settings.alarm = v.as_bool().unwrap_or(true),
            "alarm_at" => {
                let at = v.as_f64().unwrap_or(f64::from(slots::DEFAULT_ALARM_AT));
                self.settings.alarm_at = at.round().clamp(50.0, 100.0) as u8;
            }
            _ => unreachable!("checked above"),
        }
        // The next message carries it, within a second.
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Section 7.5: no message hands a display back. Stop sending and close.
        self.port = None;
        self.layout = None;
        self.mode = None;
        Ok(())
    }
}

/// The nominal size of a display. Only the LP has pixels (14 × 14 dots); the
/// others say how many digits their main number has and how many numbers they
/// show at once, so the website draws them in a sensible shape.
fn nominal_size(v: Variant) -> (u32, u32) {
    match v {
        Variant::M => (dots::SIZE as u32, dots::SIZE as u32),
        Variant::A | Variant::ASe | Variant::T => (3, 1),
        Variant::G => (2, 1),
        Variant::C => (3, 2),
        Variant::L => (3, 3),
        Variant::P | Variant::Q | Variant::H => (3, 4),
    }
}

/// The USB device release (bcdDevice) as a version, such as 1.01.
fn release(bcd: u16) -> Option<String> {
    (bcd != 0).then(|| format!("{:x}.{:02x}", bcd >> 8, bcd & 0xFF))
}

/// Opens one matched HID collection of a display (section 7.1): reads its report
/// descriptor where its form depends on it, and nothing else.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let model = models::admit(
        info.vendor_id(),
        info.product_id(),
        info.usage_page(),
        info.usage(),
        info.product_string(),
    )
    .map_err(DeviceError::Unsupported)?;
    let dev = hid_util::open_device(api, info).map_err(|e| open_error(e, HOLDERS))?;
    let mut desc = Vec::new();
    if Form::needs_descriptor(model) {
        desc = vec![0u8; hidapi::MAX_REPORT_DESCRIPTOR_SIZE];
        let n = dev
            .get_report_descriptor(&mut desc)
            .map_err(|e| DeviceError::Io(format!("reading its report descriptor: {e}")))?;
        desc.truncate(n);
    }
    let form = Form::new(model, &desc)
        .map_err(|e| DeviceError::Unsupported(format!("{}: {e}", entry.name)))?;
    tracing::info!(
        "{} at {}: message form {:?}",
        entry.name,
        info.path().to_string_lossy(),
        form.variant
    );
    let (width, height) = nominal_size(form.variant);
    let lcd_info = LcdInfo {
        id: stable_id(DRIVER, info),
        name: entry.name.into(),
        vendor: VENDOR.into(),
        driver: DRIVER.into(),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        firmware: release(info.release_number()),
        width,
        height,
        shape: LcdShape::Rectangle,
    };
    Ok(Box::new(DeepcoolDigital::new(
        lcd_info,
        form,
        Box::new(HidapiIo::new(dev)),
        Arc::new(SystemClock),
    )))
}
