//! The device model: what every lighting driver implements.

use crate::color::Rgb;
use crate::fan::{FanChannel, FanReading, FanSet};
use crate::own_effects::{OwnEffect, OwnPlay};
use crate::page::{Page, Shape, Touch};
use crate::sensor::SensorReading;
use crate::sleep::{SleepLighting, SleepShow};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How a device reaches the PC ([`Facts::link`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    /// Its own cable.
    Cable,
    /// Its own receiver (a dongle, a wireless hub).
    Receiver,
    Bluetooth,
    Network,
}

/// What a driver states about one device ([`Device::facts`]); what it leaves out isn't
/// known, and nothing is said of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Facts {
    /// How it reaches the PC, where the driver knows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    /// It reads the temperature of the coolant.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub coolant: bool,
}

/// Broad category, used for icons, default placement and grouping in the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Motherboard,
    Gpu,
    Memory,
    Fan,
    Cooler,
    LedStrip,
    Keyboard,
    Mouse,
    Mousepad,
    Headset,
    Display,
    Controller,
    PowerSupply,
    Virtual,
    Other,
}

/// Static description of a device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// Stable, unique id, used as the key in configuration. It must not change
    /// between runs for the same physical device, so build it from the driver
    /// name plus a serial number, or the USB/bus location when there is none
    /// (for example `"corsair-lighting-node:0c10:serial-1234"`).
    pub id: String,
    /// Human-readable product name.
    pub name: String,
    pub vendor: String,
    pub kind: DeviceKind,
    /// Name of the driver that controls it.
    pub driver: String,
    /// Where it is connected (HID path, bus and address, host:port, ...).
    pub location: String,
    pub serial: Option<String>,
    pub firmware: Option<String>,
    /// Catalogue id of the whole product (see [`crate::products::catalog`]), for
    /// example `"corsair.dominator_titanium"`. `None` for products Candela has no
    /// drawing of; they get a generic drawing made from their zones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
}

/// A device as the manufacturer's package has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packaged {
    /// The product's id in the package.
    pub product: String,
    /// The hardware revision the device tells.
    pub hardware: Option<String>,
}

/// What the ids of devices that go by a name somebody gave them begin with (their
/// driver): lights on the network, OpenRGB's devices and dashboard windows. Any other
/// device has the name its driver has for it.
const NAMED_BY_SOMEBODY: &[&str] = &[
    "elgato", "govee", "hue", "lifx", "nanoleaf", "openrgb", "twinkly", "window", "wiz", "wled", "yeelight",
];

/// Whether the device `id` goes by a name somebody gave it.
pub fn named_by_somebody(id: &str) -> bool {
    NAMED_BY_SOMEBODY.contains(&id.split(':').next().unwrap_or(id))
}

/// The name of the device `id` for a line of the log or an error: in quotes when
/// somebody gave it. The problem report leaves out what is in quotes, so everything
/// somebody named is written so (see `docs/develop/service.md`, "The log").
pub fn said(id: &str, name: &str) -> String {
    if named_by_somebody(id) { format!("{name:?}") } else { name.to_string() }
}

impl DeviceInfo {
    /// Its name for a line of the log or an error (see [`said`]).
    pub fn said(&self) -> String {
        said(&self.id, &self.name)
    }
}

/// Where the LEDs of a zone sit relative to each other, used to place them on the canvas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ZoneLayout {
    /// One LED, or several that always share a colour.
    Single,
    /// LEDs in a row, in index order.
    Linear,
    /// LEDs on a circle (fan rings), starting at the top, clockwise.
    Ring,
    /// A grid (keyboards). `map[row * width + col]` is the LED index in that cell.
    Matrix {
        width: u16,
        height: u16,
        map: Vec<Option<u16>>,
    },
    /// Explicit positions in 0..=1 local coordinates, one per LED.
    Points { points: Vec<[f32; 2]> },
}

/// A group of LEDs on a device: a header, a channel, a fan, a key matrix.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoneInfo {
    pub name: String,
    pub led_count: usize,
    /// `Some([min, max])` when the user must tell us how many LEDs are attached
    /// (ARGB headers, LED-strip channels). `None` when the count is fixed.
    pub resizable: Option<[usize; 2]>,
    pub layout: ZoneLayout,
    /// Optional per-LED names (key names for keyboards). Empty when unknown.
    #[serde(default)]
    pub led_names: Vec<String>,
    /// Where the zone sits in the device's unit box, `[x, y, w, h]` in 0..=1, for
    /// devices whose zones aren't stacked (an AIO: fans in a row above the pump head).
    /// `None`: the zone shares the box with the other zones without one, as
    /// horizontal bands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<[f32; 4]>,
    /// Catalogue id of the component this zone is (one fan of a hub:
    /// `"lianli.sl_inf_120"`), when it is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
}

impl ZoneInfo {
    pub fn new(name: impl Into<String>, led_count: usize, layout: ZoneLayout) -> Self {
        Self {
            name: name.into(),
            led_count,
            resizable: None,
            layout,
            led_names: Vec::new(),
            rect: None,
            product: None,
        }
    }

    pub fn resizable(mut self, min: usize, max: usize) -> Self {
        self.resizable = Some([min, max]);
        self
    }

    /// Places the zone at `[x, y, w, h]` in the device's unit box (see [`ZoneInfo::rect`]).
    pub fn with_rect(mut self, rect: [f32; 4]) -> Self {
        self.rect = Some(rect);
        self
    }

    /// Marks the zone as one catalogue component (see [`ZoneInfo::product`]).
    pub fn with_product(mut self, product: impl Into<String>) -> Self {
        self.product = Some(product.into());
        self
    }
}

/// How the device accepts colours. This decides which effects work well on it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OutputMode {
    /// Every LED can be set live, up to `max_fps` full updates per second.
    Live { max_fps: f32 },
    /// Only one colour per zone; the engine averages each zone before sending.
    ZoneColors { max_fps: f32 },
    /// No live colours: animations are uploaded and looped by the device
    /// (wireless fans). `min_interval_ms` is the minimum gap between uploads.
    LoopUpload { min_interval_ms: u32 },
    /// Only lighting that stands still: a frame goes out once the lighting has
    /// settled, at most one every `min_interval_ms`. While an effect moves on it or
    /// follows a value, it plays the one of its own effects that comes closest
    /// ([`Device::own_effects`]) or gets one colour that fits instead of its frames
    /// (see [`Engine::one_colour`](crate::Engine::one_colour)), and nothing of what
    /// plays over the lighting for a while.
    /// For devices that keep every colour they are told in their flash, and for
    /// those nobody has shown not to. The service also limits how many go out over
    /// time (its device worker).
    Still { min_interval_ms: u32 },
    /// Only built-in hardware effects; the engine does not drive it.
    EffectsOnly,
}

impl OutputMode {
    /// Maximum live frame rate, or `None` when the device cannot take live frames.
    pub fn max_fps(&self) -> Option<f32> {
        match *self {
            OutputMode::Live { max_fps } | OutputMode::ZoneColors { max_fps } => Some(max_fps),
            OutputMode::LoopUpload { .. } | OutputMode::Still { .. } | OutputMode::EffectsOnly => None,
        }
    }

    /// Whether the engine draws its lighting: live, or only what stands still.
    pub fn lit(&self) -> bool {
        self.max_fps().is_some() || self.still().is_some()
    }

    /// For a device that only takes lighting that stands still
    /// ([`OutputMode::Still`]): the least time between two frames.
    pub fn still(&self) -> Option<Duration> {
        match *self {
            OutputMode::Still { min_interval_ms } => Some(Duration::from_millis(min_interval_ms.into())),
            _ => None,
        }
    }
}

/// What one change costs the memory of a device that only takes lighting that stands
/// still ([`OutputMode::Still`]), as its driver says ([`Device::still_wear`]). The
/// service gives each such device 60 stored writes at once, then one more every ten
/// minutes, or every hour for one that stores every change for certain; the count is
/// kept over restarts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StillWear {
    /// It stores every change for certain, not only may.
    pub stores: bool,
    /// Stored writes one change costs (a card that takes three blocks for one: 3).
    pub writes: u32,
}

impl StillWear {
    /// It may store each change, in one write: what a driver that says nothing gets.
    pub const MAY_STORE: StillWear = StillWear { stores: false, writes: 1 };
    /// It stores each change for certain, in one write.
    pub const STORES: StillWear = StillWear { stores: true, writes: 1 };

    /// The same, with `writes` stored writes for each change (at least 1).
    pub const fn costing(self, writes: u32) -> Self {
        StillWear { writes: if writes == 0 { 1 } else { writes }, ..self }
    }
}

impl Default for StillWear {
    fn default() -> Self {
        Self::MAY_STORE
    }
}

/// How much a device's [warning](Device::warning) weighs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weight {
    /// Worth knowing: nothing comes to harm.
    #[default]
    Hint,
    /// Hardware may come to harm: too much current in a pin, a cooler that doesn't
    /// take the speeds, hot liquid. The alert "A device warns of danger" tells of it.
    Danger,
    /// The device itself reports that its pump fails: a danger, and the alert for a
    /// stopped pump goes off too.
    PumpFault,
}

impl Weight {
    pub fn is_hint(&self) -> bool {
        *self == Weight::Hint
    }
}

/// What a device can do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Capabilities {
    pub output: OutputMode,
    /// If set, the device reverts to its own effect unless it hears from us at least
    /// this often, so the host must call [`Device::keepalive`] (or send a frame)
    /// within this interval.
    pub keepalive_ms: Option<u32>,
    /// Free-form notes shown in the UI ("brightness capped to protect the hub", ...).
    #[serde(default)]
    pub notes: Vec<String>,
}

impl Capabilities {
    pub fn live(max_fps: f32) -> Self {
        Self {
            output: OutputMode::Live { max_fps },
            keepalive_ms: None,
            notes: Vec::new(),
        }
    }

    /// Only lighting that stands still, at most one frame every `min_interval` (see
    /// [`OutputMode::Still`]).
    pub fn still(min_interval: Duration) -> Self {
        Self {
            output: OutputMode::Still {
                min_interval_ms: min_interval.as_millis().min(u32::MAX as u128) as u32,
            },
            keepalive_ms: None,
            notes: Vec::new(),
        }
    }

    pub fn with_keepalive(mut self, every: Duration) -> Self {
        self.keepalive_ms = Some(every.as_millis().min(u32::MAX as u128) as u32);
        self
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }
}

/// When the service writes a still frame to a device again ([`Device::resend`]).
///
/// A device can take a write without showing it: a USB report gets lost, a
/// controller is busy, or the device slips back to its own effect. While the
/// lighting changes, the next frame puts that right. While it stands still, no
/// new frame comes, so the service sends the same one again: once soon after the
/// lighting stops changing, then now and then while it stays still.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resend {
    /// How long after the last change the frame goes out once more; `None`: it
    /// doesn't.
    pub first: Option<Duration>,
    /// How often it goes out after that; `None`: never again.
    pub every: Option<Duration>,
}

impl Resend {
    /// Most devices: half a second after the last change, then every 5 seconds.
    pub const DEFAULT: Self = Self {
        first: Some(Duration::from_millis(500)),
        every: Some(Duration::from_secs(5)),
    };
    /// A slow link shared with the sensors (memory and graphics cards on the
    /// SMBus): a second after the last change, then every 30 seconds.
    pub const SLOW: Self = Self {
        first: Some(Duration::from_secs(1)),
        every: Some(Duration::from_secs(30)),
    };
    /// Never: the device checks what it shows by itself, or shouldn't be written
    /// more than it must.
    pub const NEVER: Self = Self { first: None, every: None };
}

/// A wireless device's battery, as it last reported it ([`Device::battery`]). A
/// field of its own, so the website needn't read it out of a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Battery {
    /// Charge, 0 to 100, or [`Battery::UNKNOWN`] (`null` in JSON) for one whose
    /// level can't be told now: only that it is charging.
    #[serde(with = "battery_level")]
    pub percent: u8,
    /// Whether it is charging now.
    pub charging: bool,
}

impl Battery {
    /// The `percent` of a battery whose level can't be told.
    pub const UNKNOWN: u8 = u8::MAX;

    /// Charging, at a level that can't be told.
    pub const fn charging_unknown() -> Self {
        Battery { percent: Self::UNKNOWN, charging: true }
    }

    /// The level, when it is known.
    pub fn level(&self) -> Option<u8> {
        (self.percent <= 100).then_some(self.percent)
    }
}

/// [`Battery::percent`] in JSON: a number, or `null` when it can't be told.
mod battery_level {
    use super::Battery;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(percent: &u8, s: S) -> Result<S::Ok, S::Error> {
        match *percent {
            p if p <= 100 => s.serialize_u8(p),
            _ => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
        Ok(Option::<u8>::deserialize(d)?.map_or(Battery::UNKNOWN, |p| p.min(100)))
    }
}

/// One cycle of a device's lighting, for devices that play an uploaded loop on
/// their own ([`Device::plays_cycles`]): `frames` spread evenly over `period`,
/// `frames[0]` showing at `start` (and again every `period` after it). Every frame
/// holds [`Device::total_leds`] colours, as [`Device::write_frame`] gets them.
#[derive(Clone, Debug, PartialEq)]
pub struct LightCycle {
    pub frames: Vec<Vec<Rgb>>,
    pub period: Duration,
    pub start: Instant,
    /// The lighting repeats exactly, and the live frames follow this cycle.
    /// `false`: a seamless loop of lighting that never repeats (fire, twinkling),
    /// in its colours and at its speed but not in step with the live frames, so
    /// its phase doesn't matter and they can't be checked against it.
    pub exact: bool,
    /// A seamless loop over lighting that comes round (a wave under twinkling): how
    /// long it takes to. The loop is a whole number of these laps, and a device that
    /// can't hold all of it plays as many whole laps of it as it can. `None`: any
    /// part will do. Either way, not less than
    /// [`seamless_least`](crate::engine::seamless_least) unless even that doesn't
    /// fit with its frames thinned out.
    pub lap: Option<Duration>,
    /// A seamless loop's first frames as drawn, before its end was faded into them
    /// (a second of them): a part of the loop fades its own end into these.
    pub unfaded: Vec<Vec<Rgb>>,
    /// The first frames of a seamless loop's shortest part
    /// ([`seamless_least`](crate::engine::seamless_least)) as a loop of its own, the
    /// frames after that part faded into them as the engine fades (empty when the
    /// loop is no longer than that).
    pub shortest: Vec<Vec<Rgb>>,
}

/// How a device that plays loops shows the lighting now ([`Device::playback`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Playback {
    /// The device plays a loop of the lighting on its own: `frames` frames over
    /// `period_s` seconds, `fps` a second. `seamless`: some seconds of lighting
    /// that never repeats, their end faded into their start (see [`LightCycle`]).
    Loop { frames: usize, period_s: f32, fps: f32, seamless: bool },
    /// Every change is sent as it comes: `fps` changes a second really went out
    /// lately, at most `max_fps` (the link's limit). `reason`: why it isn't played
    /// as a loop, when that is known ("the effect reacts to sound").
    Live { fps: f32, max_fps: f32, reason: Option<String> },
    /// The device runs effects of its own that match the lighting, set once and
    /// animated by the device on its own clock (the wired SL-INF hub's breathing or
    /// rainbow): smooth, but not in step with other devices. `what`: where it runs
    /// which, in a few words for the user; `fps`: the live updates a second that
    /// still went out lately for the rest of it (0 when the device runs it all).
    Builtin { what: String, fps: f32 },
}

impl Playback {
    /// The frames a second the device really shows changing: the loop's rate, or
    /// the changes sent live.
    pub fn fps(&self) -> f32 {
        match self {
            Self::Loop { fps, .. } | Self::Live { fps, .. } | Self::Builtin { fps, .. } => *fps,
        }
    }
}

/// The input type and limits of a [`DeviceOption`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OptionKind {
    /// A number in `min..=max`, shown as a slider in steps of `step`.
    Number {
        min: f64,
        max: f64,
        step: f64,
        #[serde(default)]
        unit: String,
    },
    /// On or off.
    Bool,
    /// One of `options`.
    Choice { options: Vec<String> },
    /// A colour, `"#rrggbb"` (lower case once checked).
    Color,
}

/// A driver setting the user can change, such as a power limit. The service stores
/// the chosen values per device and applies them with [`Device::set_option`] every
/// time the device is opened, except settings the device keeps itself
/// ([`DeviceOption::on_device`], such as a mouse's DPI).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceOption {
    /// Stable key, e.g. `"power_limit"`.
    pub key: String,
    pub label: String,
    /// One or two sentences for the UI: what it does and why the default is what it is.
    #[serde(default)]
    pub help: String,
    #[serde(flatten)]
    pub kind: OptionKind,
    /// Current value.
    pub value: serde_json::Value,
    pub default: serde_json::Value,
    /// Where the UI shows it: [`OPTION_GROUP_LIGHTING`] (the device's built-in
    /// lighting, in its Lighting menu), [`OPTION_GROUP_OUTPUT`] (how Candela sends
    /// its colours, also in the Lighting menu), [`OPTION_GROUP_LAYOUT`] (physical
    /// setup, in LED layout), [`OPTION_GROUP_MOUSE`] (a mouse's own settings, in its
    /// Mouse menu), [`OPTION_GROUP_AUDIO`] (a headset's own settings, in its Headset
    /// menu), or `None` (Settings, driver options).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The device keeps this setting in its own memory (a mouse's DPI, polling rate):
    /// its value is read from the device (`null` until read, see
    /// [`Device::refresh`]), and the service neither saves it nor applies it again
    /// when the device opens. Setting it may write the device's memory; it is only
    /// ever set when the user changes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_device: bool,
    /// It can also be set for now ([`Device::set_option_for_now`]): a profile may set
    /// it while it runs, and the device's memory isn't written.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_now: bool,
}

/// [`DeviceOption::group`] of a mouse's own settings (DPI, polling rate, lift-off
/// distance), in its Mouse menu.
pub const OPTION_GROUP_MOUSE: &str = "mouse";

/// [`DeviceOption::group`] of built-in lighting choices (the device's own effects,
/// colours and speed).
pub const OPTION_GROUP_LIGHTING: &str = "lighting";
/// [`DeviceOption::group`] of physical setup choices (product variant, orientation,
/// what is fitted).
pub const OPTION_GROUP_LAYOUT: &str = "layout";
/// [`DeviceOption::group`] of settings that only matter while Candela sends the
/// colours (how often it updates the device, live fan colours). The website shows
/// them with the lighting, so it needn't recognise them by their wording.
pub const OPTION_GROUP_OUTPUT: &str = "output";
/// [`DeviceOption::group`] of a headset's own audio settings (sidetone, microphone
/// level, auto-off, equaliser), in its Headset menu.
pub const OPTION_GROUP_AUDIO: &str = "audio";
/// [`DeviceOption::group`] of a part's use: who drives it, Candela or another
/// program (a memory kit's sticks, `s19_lit_by`). The website shows these with the
/// device's hand-off to other programs.
pub const OPTION_GROUP_USE: &str = "use";

impl DeviceOption {
    /// A numeric option whose value is currently `value`.
    pub fn number(
        key: impl Into<String>,
        label: impl Into<String>,
        help: impl Into<String>,
        (min, max, step): (f64, f64, f64),
        unit: impl Into<String>,
        value: f64,
        default: f64,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            help: help.into(),
            kind: OptionKind::Number {
                min,
                max,
                step,
                unit: unit.into(),
            },
            value: value.into(),
            default: default.into(),
            group: None,
            on_device: false,
            for_now: false,
        }
    }

    /// An on/off option whose value is currently `value`.
    pub fn boolean(
        key: impl Into<String>,
        label: impl Into<String>,
        help: impl Into<String>,
        value: bool,
        default: bool,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            help: help.into(),
            kind: OptionKind::Bool,
            value: value.into(),
            default: default.into(),
            group: None,
            on_device: false,
            for_now: false,
        }
    }

    /// A choice option whose value is currently `value`.
    pub fn choice(
        key: impl Into<String>,
        label: impl Into<String>,
        help: impl Into<String>,
        options: &[&str],
        value: &str,
        default: &str,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            help: help.into(),
            kind: OptionKind::Choice {
                options: options.iter().map(|o| o.to_string()).collect(),
            },
            value: value.into(),
            default: default.into(),
            group: None,
            on_device: false,
            for_now: false,
        }
    }

    /// A colour option whose value is currently `value`.
    pub fn color(
        key: impl Into<String>,
        label: impl Into<String>,
        help: impl Into<String>,
        value: Rgb,
        default: Rgb,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            help: help.into(),
            kind: OptionKind::Color,
            value: value.to_string().into(),
            default: default.to_string().into(),
            group: None,
            on_device: false,
            for_now: false,
        }
    }

    /// Puts the option in a UI group (see [`DeviceOption::group`]).
    pub fn in_group(mut self, group: &str) -> Self {
        self.group = Some(group.to_string());
        self
    }

    /// Marks a setting the device keeps itself (see [`DeviceOption::on_device`]),
    /// with its value as last read from the device (`None`: not read yet).
    pub fn on_device(mut self, value: Option<serde_json::Value>) -> Self {
        self.on_device = true;
        self.value = value.unwrap_or(serde_json::Value::Null);
        self
    }

    /// Marks a setting that can also be set for now (see [`DeviceOption::for_now`]).
    pub fn for_now(mut self) -> Self {
        self.for_now = true;
        self
    }

    /// [`DeviceOption::check`], with a number moved to the nearest of its steps and
    /// written as a whole number where it is one: two values that mean the same are
    /// equal.
    pub fn fit(&self, value: &serde_json::Value) -> DeviceResult<serde_json::Value> {
        let value = self.check(value)?;
        let (OptionKind::Number { min, max, step, .. }, Some(v)) = (&self.kind, value.as_f64()) else {
            return Ok(value);
        };
        let v = if *step > 0.0 { (min + ((v - min) / step).round() * step).clamp(*min, *max) } else { v };
        Ok(plain_number(v))
    }

    /// Checks that `value` fits this option and returns it normalised (numbers
    /// clamped to the range, colours as lower-case `#rrggbb`). Drivers can call
    /// this at the top of `set_option`.
    pub fn check(&self, value: &serde_json::Value) -> DeviceResult<serde_json::Value> {
        let bad = || DeviceError::Unsupported(format!("invalid value {value} for {}", self.key));
        match &self.kind {
            OptionKind::Number { min, max, .. } => {
                let v = value.as_f64().filter(|v| v.is_finite()).ok_or_else(bad)?;
                Ok(v.clamp(*min, *max).into())
            }
            OptionKind::Bool => value.as_bool().map(Into::into).ok_or_else(bad),
            OptionKind::Choice { options } => match value.as_str() {
                Some(s) if options.iter().any(|o| o == s) => Ok(value.clone()),
                _ => Err(bad()),
            },
            OptionKind::Color => value
                .as_str()
                .and_then(Rgb::from_hex)
                .map(|c| c.to_string().into())
                .ok_or_else(bad),
        }
    }
}

/// `v` as JSON: a whole number without a fraction, so that 800 and 800.0 are equal.
pub fn plain_number(v: f64) -> serde_json::Value {
    if v.fract() == 0.0 && v.abs() < 1e15 { (v as i64).into() } else { v.into() }
}

/// A device's structured physical setup, for devices that need more than options
/// (an LS100's strips around a monitor). See [`Device::setup`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Setup {
    /// What kind of setup it is, e.g. `"monitor_backlight"`.
    pub kind: String,
    /// The current setup, in the form [`Device::set_setup`] takes.
    pub value: serde_json::Value,
    /// Limits and choices for an editor.
    pub limits: serde_json::Value,
    /// What looks wrong but is allowed (a strip longer than its monitor edge).
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Whether the LEDs on a port can be counted by lighting them
/// ([`Device::count_leds`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CountPort {
    /// The most LEDs that can be lit.
    pub max: usize,
    /// Why they can't be counted.
    pub cant: Option<String>,
}

/// The white the counted LEDs get: bright enough to see, and together no more than
/// about 2 A (an LED takes up to 50 mA), well under what a 3 A header gives.
pub fn count_white(leds: usize) -> Rgb {
    let share = (40.0 / leds.max(1) as f32).min(0.4);
    let v = (share * 255.0).round().max(8.0) as u8;
    Rgb::new(v, v, v)
}

/// Errors a driver can report.
#[derive(Clone, Debug, thiserror::Error)]
pub enum DeviceError {
    #[error("I/O error: {0}")]
    Io(String),
    #[error("timed out waiting for the device")]
    Timeout,
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("not supported: {0}")]
    Unsupported(String),
    #[error("device disconnected")]
    Disconnected,
    /// The device stopped taking commands (a write timed out) while it is still
    /// plugged in, and only resetting it brings it back (its USB connection or its
    /// power; closing and opening it again doesn't). The driver has closed it and
    /// sends it nothing more; the service opens it again only now and then (see its
    /// device worker). The text tells the user what to do, in a sentence or two.
    #[error("{0}")]
    NotAnswering(String),
}

pub type DeviceResult<T> = Result<T, DeviceError>;

/// A lighting device under host control.
///
/// Each device is owned by one worker thread, so implementations may block on I/O,
/// but should use timeouts (never wait forever on a reply).
///
/// Rules every driver must follow:
/// - Never write the device's non-volatile memory (flash/EEPROM "save" commands)
///   from `start`, `write_frame`, `keepalive`, `stop` or `show_sleep`. Live effects
///   must never wear out the device. Only `store_sleep_effect` may, when the user
///   chooses an effect the device keeps for the sleep, and `keeps_keys`, when the user
///   changes what a key does. A device that stores every colour by itself, with no way
///   to show one without that, may be driven as [`OutputMode::Still`] and nothing else:
///   its frames then only follow changes of the lighting, the brightness and the accent
///   colour. Its driver sends none the device already shows, and at `stop` nothing, or
///   once what it showed before Candela.
/// - Respect the device's limits (packet pacing, brightness caps) inside the driver;
///   the engine only promises not to exceed [`OutputMode::max_fps`].
pub trait Device: Send {
    fn info(&self) -> &DeviceInfo;

    /// Zones in output order. `write_frame` receives the LEDs of all zones
    /// concatenated in this order.
    fn zones(&self) -> &[ZoneInfo];

    /// Asked when the device is opened, after each start and change of its settings, and
    /// about once a second: a lamp may learn only once it runs whether it keeps the colours
    /// it is told ([`OutputMode::Still`], which is what it says until it is certain).
    fn capabilities(&self) -> Capabilities;

    /// Changes the LED count of a resizable zone (see [`ZoneInfo::resizable`]).
    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        let _ = (zone, led_count);
        Err(DeviceError::Unsupported("zone is not resizable".into()))
    }

    /// Takes control: switch the device into its software/direct mode.
    fn start(&mut self) -> DeviceResult<()>;

    /// Shows one frame. `colors.len()` equals [`Device::total_leds`].
    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()>;

    /// Shows one frame like [`Device::write_frame`], for a device that sends it in
    /// parts that go out one after another with time between them (a fan hub's
    /// ports, each followed by a pause): before each part after the first, the
    /// driver may ask `fresher` for the lighting as it stands by then, and send
    /// that part and the rest from it, so the last part isn't older than the
    /// first by the time it shows. `fresher` returns `None` when nothing changed
    /// since the frame it gave last (or `colors`), else a frame of the same
    /// length. The service calls this instead of `write_frame` only for devices
    /// slower than the render loop. Default: `write_frame(colors)`.
    fn write_frame_fresh(
        &mut self,
        colors: &[Rgb],
        fresher: &mut dyn FnMut() -> Option<Vec<Rgb>>,
    ) -> DeviceResult<()> {
        let _ = fresher;
        self.write_frame(colors)
    }

    /// For a device that only takes lighting that stands still ([`OutputMode::Still`]):
    /// what one change costs its memory, which sets how many go out over time (see
    /// [`StillWear`]). Default: [`StillWear::MAY_STORE`].
    fn still_wear(&self) -> StillWear {
        StillWear::MAY_STORE
    }

    /// The effects it plays by itself that may stand in for Candela's, for a device that
    /// only takes lighting that stands still ([`OutputMode::Still`]; see
    /// [`crate::own_effects`]). Asked when the device is opened and after a change of its
    /// options, setup or zones, not after [`Device::start`]. Default: none.
    fn own_effects(&self) -> Vec<OwnEffect> {
        Vec::new()
    }

    /// Plays one of its [own effects](Device::own_effects) until the next frame or the
    /// next play. It counts like a frame: it comes once the lighting has settled, seldom,
    /// and never twice the same. The driver sends nothing the device shows already, such
    /// as a pace that comes to the same step on it.
    fn play_own(&mut self, play: &OwnPlay) -> DeviceResult<()> {
        Err(DeviceError::Unsupported(format!("no effect {} of its own", play.id)))
    }

    /// Called when no new frame was sent within the keepalive interval.
    fn keepalive(&mut self) -> DeviceResult<()> {
        Ok(())
    }

    /// When the service writes an unchanged frame again while the lighting stands
    /// still (see [`Resend`]). Default: [`Resend::DEFAULT`].
    fn resend(&self) -> Resend {
        Resend::DEFAULT
    }

    /// Forgets what the driver believes the device shows, so the next
    /// [`Device::write_frame`] sends every LED, also those it thinks unchanged.
    /// Called before a still frame is written again. Default: nothing to forget.
    fn forget_shown(&mut self) {}

    /// Why the device's connection was lost, in a few plain words, after it
    /// returned [`DeviceError::Disconnected`] (or kept failing): "the NVIDIA driver
    /// invalidated its handle to the card (NVAPI status -10)". The service logs it
    /// and shows it instead of only "device disconnected". Default: nothing more
    /// is known.
    fn lost_because(&self) -> Option<String> {
        None
    }

    /// Driver settings the user can change (power limits, quirks), with current values.
    fn options(&self) -> Vec<DeviceOption> {
        Vec::new()
    }

    /// Changes one option from [`Device::options`]. May be called before [`Device::start`]
    /// (when restoring saved settings) or while running; takes effect from the next frame.
    /// Never persists anything on the device itself.
    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let _ = value;
        Err(DeviceError::Unsupported(format!("no option {key}")))
    }

    /// Sets one option marked [`DeviceOption::for_now`] until the device loses power or
    /// is told otherwise: at once, and **never** with a write to its memory. Profiles
    /// set options with this at every start of a game, so a save here would wear the
    /// memory out. Mark an option only when it is known that the device keeps nothing
    /// of it by itself, and that setting the old value again undoes all of it.
    ///
    /// The service notes the device's own value first and sets it again the same way
    /// when the profile ends. Many devices save everything they have at the moment,
    /// not one setting: so before it calls [`Device::set_option`] for a setting the
    /// device keeps, the service sets the own values again, and what the profile
    /// wants after it. A driver needs to do nothing for that. Only `set_option` is
    /// guarded so: a driver that saves anywhere else must not mark options.
    fn set_option_for_now(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let _ = value;
        Err(DeviceError::Unsupported(format!("{key} can't be set for now")))
    }

    /// Reads the options marked [`DeviceOption::for_now`] again. It is called about
    /// once a minute while a profile sets one, so it should read no more than those.
    /// Default: everything ([`Device::refresh`]).
    fn refresh_for_now(&mut self) -> DeviceResult<()> {
        self.refresh()
    }

    /// Counts how often the device was found awake again after it hadn't answered
    /// (a wireless mouse that slept or was switched off): it may have forgotten what
    /// was set for now.
    fn times_back(&self) -> u32 {
        0
    }

    /// A name for the device itself, the same whichever way it is connected: a mouse
    /// has one id on its cable and another through its receiver. What was set on it
    /// for now is noted by this name. Default: its id.
    fn itself(&self) -> String {
        self.info().id.clone()
    }

    /// The product's drawing and LED geometry in millimetres (see
    /// [`crate::products`]), built from the same model as [`Device::zones`]. `None`
    /// for products Candela has no drawing of: they get a generic one made from the
    /// zones.
    fn drawing(&self) -> Option<crate::products::Drawing> {
        None
    }

    /// Which product of a manufacturer's package it is; none for Candela's own drivers.
    fn packaged(&self) -> Option<Packaged> {
        None
    }

    /// Its page beside Candela's own tabs (a manufacturer's package describes one).
    fn page(&self) -> Option<Arc<Page>> {
        None
    }

    /// A button of its page was pressed.
    fn press(&mut self, button: &str) -> DeviceResult<()> {
        Err(DeviceError::Unsupported(format!("no button {button}")))
    }

    /// What drawing area `area` of its page shows now.
    fn draw(&mut self, area: &str) -> DeviceResult<Vec<Shape>> {
        Err(DeviceError::Unsupported(format!("no drawing area {area}")))
    }

    /// A click or drag on a drawing area of its page.
    fn touch(&mut self, touch: &Touch) -> DeviceResult<()> {
        Err(DeviceError::Unsupported(format!("no drawing area {}", touch.area)))
    }

    /// The structured physical setup (an LS100's strips), for devices that need more
    /// than options; `None` when the device has none.
    fn setup(&self) -> Option<Setup> {
        None
    }

    /// Changes the setup ([`Setup::value`]). May change the zones; like options, it may
    /// be called before [`Device::start`], and never persists anything on the device.
    fn set_setup(&mut self, value: &serde_json::Value) -> DeviceResult<()> {
        let _ = value;
        Err(DeviceError::Unsupported("this device has no setup".into()))
    }

    /// Whether the LED count of its ports may be changed for some minutes and put
    /// back, for [`Device::count_leds`]: only when [`Device::set_zone_size`] leaves
    /// nothing on the device. `Ok` with the most LEDs all its ports together may be
    /// given for that (`usize::MAX`: no limit), else why not.
    fn lend_ports(&self) -> Result<usize, String> {
        Err("changing its LED count for a moment isn't known to be safe on this controller".into())
    }

    /// Per channel of its shared channel setup ([`crate::products::channels`]),
    /// whether its LEDs can be counted ([`Device::count_leds`]); empty for a device
    /// without that setup.
    fn count_ports(&self) -> Vec<CountPort> {
        Vec::new()
    }

    /// Helps the user count the LEDs on a port: lights the first `leds` LEDs of
    /// channel `port` white and nothing else on the device, until told to stop
    /// (`None`), stopped, or changed in any other way. Meanwhile frames aren't
    /// shown; its zones, setup and drawing stay as they are for the caller, and
    /// nothing is kept on the device.
    fn count_leds(&mut self, port: Option<(usize, usize)>) -> DeviceResult<()> {
        match port {
            None => Ok(()),
            Some(_) => Err(DeviceError::Unsupported("this device has no plain LED port".into())),
        }
    }

    /// Reads again what the device keeps itself (its [`DeviceOption::on_device`]
    /// settings, a battery level), when the user opens those settings. Called on the
    /// device's thread, also while the lighting isn't started. Default: nothing to read.
    fn refresh(&mut self) -> DeviceResult<()> {
        Ok(())
    }

    /// What the driver knows for certain about this device, for its About tab: how it
    /// reaches the PC, whether it reads a coolant temperature. Default: nothing
    /// stated, and the page says nothing.
    fn facts(&self) -> Facts {
        Facts::default()
    }

    /// How "Detect connected devices" works for it: whether it reports what is
    /// plugged into it ([`Device::detect_attached`]), and whether its LED channels are
    /// set up step by step by lighting LEDs (protocol description
    /// `docs/protocols/attached-device-detection.md`). Default: neither.
    ///
    /// The Commander Core (XT, DUO) answers neither yet, so it has no button: what it
    /// found on its ports when it opened (the driver's `Found`) is mapped onto
    /// [`crate::attached::Attached`] in its `detect_attached`, with `detection`
    /// saying [`crate::attached::Detection::READS`]. Nothing else needs to change for
    /// it: the service and the website go by these two methods only.
    fn detection(&self) -> crate::attached::Detection {
        crate::attached::Detection::NONE
    }

    /// Reads what is plugged into it: the devices on each LED channel, what each fan
    /// header found, which probes are connected. Only ever reads (and, where the
    /// device can't be asked again without a reset, reports what it found when it
    /// was opened); never writes a setting and never saves anything on the device.
    /// Called on the device's thread, also while the lighting isn't started. Default:
    /// it can't tell.
    fn detect_attached(&mut self) -> DeviceResult<crate::attached::Attached> {
        Err(DeviceError::Unsupported("this device can't tell what is plugged into it".into()))
    }

    /// The keyboard as one that keeps what its keys do itself and lets Candela read and
    /// change it (see [`crate::keymap`]); `None` for every other device. Called on the
    /// device's thread, also while the lighting isn't started; changing a key is the one
    /// thing that writes the device's memory here, and only when the user asks for it.
    fn keeps_keys(&mut self) -> Option<Box<dyn crate::keymap::KeepsKeys + '_>> {
        None
    }

    /// The keys that only this keyboard tells of while Candela has its lighting (see
    /// [`crate::heard`]), for someone else to listen to; `None` for every other device.
    /// Asked once, right after the device was opened. Default: `None`.
    fn hears_keys(&self) -> Option<std::sync::Arc<dyn crate::heard::HearsKeys>> {
        None
    }

    /// The battery as the device last reported it (read by [`Device::refresh`] or
    /// while it runs); `None` for devices without one, or before it was read.
    /// With several devices behind one receiver, the emptiest of those there now.
    /// `None` while the device sleeps, is off or gone: an old level would be shown
    /// as today's and keep a low-battery alert on.
    fn battery(&self) -> Option<Battery> {
        None
    }

    /// Whether the device can play an uploaded loop on its own, smoother than its
    /// live link allows (wireless fans): the service then offers it
    /// [`Device::offer_cycle`] whenever the lighting changes. Default: no.
    fn plays_cycles(&self) -> bool {
        false
    }

    /// One cycle of the lighting the device's frames come from, or why there is
    /// none ("the effect reacts to sound"), for a device that
    /// [plays cycles](Device::plays_cycles). The live frames keep coming through
    /// [`Device::write_frame`] either way: the device plays an exact cycle while
    /// they match it, a seamless one until it is offered something else. Offered
    /// at once after a change, and an exact one again now and then while nothing
    /// changes. Default: ignored.
    fn offer_cycle(&mut self, cycle: Result<LightCycle, String>) -> DeviceResult<()> {
        let _ = cycle;
        Ok(())
    }

    /// Whether a device slower than the render loop gets the frames as they come,
    /// rather than the lighting for the moment each write goes out
    /// ([`Device::write_frame_fresh`]): a device that holds its live frames up
    /// against the loop it plays (wireless fans). Default: whether it
    /// [plays cycles](Device::plays_cycles).
    fn frames_as_they_come(&self) -> bool {
        self.plays_cycles()
    }

    /// For a device that [plays cycles](Device::plays_cycles): whether it plays one
    /// now (or runs effects of its own instead), or sends live frames and why.
    /// Default: `None`.
    fn playback(&self) -> Option<Playback> {
        None
    }

    /// Something the user should know about the device now, while it is open, in
    /// a sentence or two: it can't be reached, or part of it is out of place and
    /// what Candela does about it. Shown on its page and in the Devices list's
    /// "Needs attention" group; read about once a second while it runs. Not an
    /// error: the device keeps running. Default: none.
    fn warning(&self) -> Option<String> {
        None
    }

    /// How much its [warning](Device::warning) weighs now. Default: a hint.
    fn warning_weight(&self) -> Weight {
        Weight::Hint
    }

    /// The program the driver steps aside for now, which may set the device's fans
    /// itself (Corsair's older Asetek coolers through Corsair's driver while iCUE runs).
    /// Fan control then lets go of the managed channels (their exit settings and a
    /// release) and sends them nothing more but full speed at a critical temperature;
    /// the emergency service still rescues them. Read about once a second while it
    /// runs. Default: none.
    fn fans_left_to(&self) -> Option<String> {
        None
    }

    /// Uploads a looping animation (only for [`OutputMode::LoopUpload`] devices).
    fn upload_loop(&mut self, frames: &[Vec<Rgb>], frame_interval_ms: u32) -> DeviceResult<()> {
        let _ = (frames, frame_interval_ms);
        Err(DeviceError::Unsupported("loop upload".into()))
    }

    /// Fan and pump channels this device drives (see [`crate::fan`]), usually its
    /// product model's ([`crate::products::ProductModel::fan_channels`]). Default:
    /// none. May change with an option or the setup (fans per hub port, an AIO's
    /// version).
    fn fan_channels(&self) -> Vec<FanChannel> {
        Vec::new()
    }

    /// Sets one fan channel. Called on the device's thread, about once a second for
    /// every channel the user put under Candela's control (also while the lighting
    /// isn't started), so the driver decides what actually goes out: changed values
    /// at once, unchanged ones only as the hardware's keepalive needs. A channel is
    /// never set before the user chooses a mode for it. A driver should still take
    /// commands for a channel it stopped listing (a hub port set to 0 fans): the
    /// service then sends its exit setting and a release. A driver may only note the
    /// duties and send them together in [`Device::fan_readings`], which the service
    /// calls after every round of them, or with the release of its last channel.
    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let _ = set;
        Err(DeviceError::Unsupported(format!("no fan channel {channel}")))
    }

    /// The channels' current speeds, about once a second; also called without a
    /// [`Device::set_fan`] before it, while the maker's program runs the fans: the
    /// driver must not send older duties then. A driver may query the
    /// device for channels that were set (and not released) since it was opened, but
    /// does no fan I/O for the others: their readings come from what it already
    /// knows, or are empty. (While it reads some, it may read the others' speeds
    /// along with them where a read changes nothing, as the Commander Pro does.)
    fn fan_readings(&mut self) -> Vec<FanReading> {
        Vec::new()
    }

    /// Makes the fans and pumps safe after Candela ended without letting go of them (a
    /// crash, a freeze): Candela's emergency service opened the device afresh for this
    /// alone, without [`Device::start`], and gives each channel in `sets` its rescue,
    /// [`FanSet::Hardware`] or full speed ([`FanSet::Duty`]), pumps first. Nothing else
    /// goes out: no lighting, no screen, no setting. The device is dropped afterwards,
    /// without [`Device::stop`]; the call comes again after a pause, while the device's
    /// time lasts, for the channels whose sets failed, didn't read back or whose release
    /// failed. Only channels whose driver marks them [`crate::fan::RescueBy::OneSet`]
    /// get here. A driver whose description gives a sequence for this (a helper that
    /// makes the device safe after a crash) sends that instead. Default: each channel's
    /// set; the readings (a driver that only notes duties sends them with these), where
    /// a duty read back must match; then a release of each ([`FanSet::Release`]), which
    /// must not fail either: a driver's release fails while what it was set to hasn't
    /// gone out. The result: per channel, whether its set went out (and read back,
    /// where the driver tells).
    fn rescue_fans(&mut self, sets: &[(String, FanSet)]) -> Vec<(String, DeviceResult<()>)> {
        let mut done: Vec<(String, DeviceResult<()>)> =
            sets.iter().map(|(channel, set)| (channel.clone(), self.set_fan(channel, *set))).collect();
        let readings = self.fan_readings();
        let channels = self.fan_channels();
        for ((channel, set), (_, result)) in sets.iter().zip(done.iter_mut()) {
            let FanSet::Duty(duty) = *set else {
                continue;
            };
            let want = channels.iter().find(|c| c.id == *channel).map_or(duty, |c| c.clamp(duty));
            let got = readings.iter().find(|r| r.channel == *channel).and_then(|r| r.duty);
            match got {
                Some(got) if result.is_ok() && (got - want).abs() > 1.0 => {
                    *result = Err(DeviceError::Protocol(format!("it reads {got:.0} %, not {want:.0} %")));
                }
                _ => {}
            }
        }
        for ((channel, _), (_, result)) in sets.iter().zip(done.iter_mut()) {
            match self.set_fan(channel, FanSet::Release) {
                Err(e) if result.is_ok() => {
                    *result = Err(match e {
                        DeviceError::Disconnected => e,
                        e => DeviceError::Io(format!("its release failed: {e}")),
                    });
                }
                _ => {}
            }
        }
        done
    }

    /// Sensors the device measures itself, such as an AIO's coolant temperature, read
    /// with the fan readings. Ids are unique across devices (start them with the
    /// device id). The same rule as for [`Device::fan_readings`] applies.
    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        Vec::new()
    }

    /// The CPU's and the graphics card's temperature now, in °C, for a device whose
    /// own fan curves follow the ones the PC tells it, or whose driver needs them to
    /// keep fans nobody chose safe; `None`: no fresh reading, or a critical one. The
    /// service calls it about once a second, only for such devices, on the device's
    /// thread. Sends nothing by itself. Default: ignored.
    fn tell_temperatures(&mut self, cpu: Option<f32>, gpu: Option<f32>) {
        let _ = (cpu, gpu);
    }

    /// What it can show while the PC sleeps or is off (see [`crate::sleep`]).
    /// Default: off and dimmed, as frames.
    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::off_and_dim()
    }

    /// Shows what the user chose for the sleep, just before the PC sleeps, shuts down
    /// or signs out. The service sends nothing more until the PC wakes (then
    /// [`Device::stop_keeping`] and [`Device::start`]) or it ends (then it stays: no `stop`;
    /// after an error it is stopped as usual).
    /// A [stored](crate::sleep::SleepEffect::stored) effect is switched to, never
    /// written: this must not write flash. Default: off and dimmed as frames
    /// ([`crate::sleep::show_as_frames`]), no effects of its own.
    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        crate::sleep::show_as_frames(self, show)
    }

    /// Writes a [stored](crate::sleep::SleepEffect::stored) effect into the device's
    /// flash. Called only when the user chooses it, never at a sleep, while the
    /// device runs.
    fn store_sleep_effect(&mut self, id: &str) -> DeviceResult<()> {
        Err(DeviceError::Unsupported(format!("no stored effect {id}")))
    }

    /// Releases control and leaves the device in a sensible hardware state.
    fn stop(&mut self) -> DeviceResult<()>;

    /// Whether [`Device::stop`] would now write a change the device may store: a driver
    /// that gives back at its stop what the device showed before Candela, on a device
    /// that only takes lighting that stands still. The service counts such a stop as
    /// one of the device's stored writes, and while its record of them allows none it
    /// lets go with [`Device::stop_keeping`] instead. Default: no.
    fn stop_stores(&self) -> bool {
        false
    }

    /// Lets go of the device and leaves it as it is, where [`Device::stop`] would give
    /// back what it showed before Candela: at a wake, right before the start that takes
    /// it again, and while its record of stored writes allows no more
    /// ([`Device::stop_stores`]). Default: [`Device::stop`].
    fn stop_keeping(&mut self) -> DeviceResult<()> {
        self.stop()
    }

    fn total_leds(&self) -> usize {
        self.zones().iter().map(|z| z.led_count).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A hub whose port 2 runs at 20 % whatever it is told.
    struct Hub {
        info: DeviceInfo,
        sent: Vec<String>,
        duty: [Option<f32>; 2],
    }

    impl Device for Hub {
        fn info(&self) -> &DeviceInfo {
            &self.info
        }
        fn zones(&self) -> &[ZoneInfo] {
            &[]
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities::live(30.0)
        }
        fn start(&mut self) -> DeviceResult<()> {
            self.sent.push("start".into());
            Ok(())
        }
        fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
            self.sent.push("frame".into());
            Ok(())
        }
        fn stop(&mut self) -> DeviceResult<()> {
            self.sent.push("stop".into());
            Ok(())
        }
        fn fan_channels(&self) -> Vec<FanChannel> {
            vec![FanChannel::fan("p1", "Port 1", 1), FanChannel::fan("p2", "Port 2", 1), FanChannel::pump("pump", "Pump", 60.0)]
        }
        fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
            self.sent.push(format!("{channel} {set:?}"));
            match (channel, set) {
                ("p1", FanSet::Duty(d)) => self.duty[0] = Some(d),
                ("p2", FanSet::Duty(_)) => self.duty[1] = Some(20.0),
                ("gone", _) => return Err(DeviceError::Unsupported("no channel gone".into())),
                // Its duty waits for the device, so it can't be let go of yet.
                ("held", FanSet::Release) => return Err(DeviceError::Io("not out yet".into())),
                _ => {}
            }
            Ok(())
        }
        fn fan_readings(&mut self) -> Vec<FanReading> {
            self.sent.push("read".into());
            vec![FanReading::new("p1", Some(900), self.duty[0]), FanReading::new("p2", Some(400), self.duty[1])]
        }
    }

    /// The default rescue: each set, the readings once (where a duty read back must
    /// match), then a release of each; nothing else, no start and no stop. A release
    /// that fails (the set hasn't gone out yet) fails the channel's rescue.
    #[test]
    fn the_default_rescue_sends_each_set_reads_back_and_releases() {
        let info = DeviceInfo {
            id: "hub".into(),
            name: "Hub".into(),
            vendor: "Test".into(),
            kind: DeviceKind::Cooler,
            driver: "test".into(),
            location: "memory".into(),
            serial: None,
            firmware: None,
            product: None,
        };
        let mut hub = Hub { info, sent: Vec::new(), duty: [None; 2] };
        let sets: Vec<(String, FanSet)> = [
            ("pump", FanSet::Duty(100.0)),
            ("p1", FanSet::Duty(100.0)),
            ("p2", FanSet::Duty(100.0)),
            ("gone", FanSet::Hardware),
            ("held", FanSet::Duty(100.0)),
        ]
        .into_iter()
        .map(|(c, s)| (c.to_string(), s))
        .collect();
        let done = hub.rescue_fans(&sets);
        assert_eq!(
            hub.sent,
            [
                "pump Duty(100.0)", "p1 Duty(100.0)", "p2 Duty(100.0)", "gone Hardware", "held Duty(100.0)", "read",
                "pump Release", "p1 Release", "p2 Release", "gone Release", "held Release",
            ]
        );
        let ok: Vec<(&str, bool)> = done.iter().map(|(c, r)| (c.as_str(), r.is_ok())).collect();
        // The pump reads no duty: its set counts. Port 2 doesn't read back 100 %. The
        // last one's set was taken, but it can't be let go of: not out yet.
        assert_eq!(ok, [("pump", true), ("p1", true), ("p2", false), ("gone", false), ("held", false)]);
        assert!(done[2].1.as_ref().unwrap_err().to_string().contains("20 %"));
        assert!(done[4].1.as_ref().unwrap_err().to_string().contains("its release failed: I/O error: not out yet"));
    }

    /// The problem report leaves out what is in quotes: a name somebody gave has them.
    #[test]
    fn a_name_somebody_gave_is_said_in_quotes() {
        assert_eq!(said("nanoleaf:S1", "Mia"), r#""Mia""#);
        assert_eq!(said("openrgb:127.0.0.1:6742:x", "Mia's \"desk\""), r#""Mia's \"desk\"""#);
        assert_eq!(said("window:mirror", "Mia"), r#""Mia""#);
        assert_eq!(said("lianli_uni_hub:0cf2:a100", "UNI HUB"), "UNI HUB");
        assert!(!named_by_somebody("wled_like:1") && named_by_somebody("wled"));
    }

    #[test]
    fn option_serialises_flat_and_checks_values() {
        let o = DeviceOption::number(
            "power_limit",
            "Power limit",
            "help",
            (0.1, 1.0, 0.05),
            "",
            0.4,
            0.4,
        );
        let v = serde_json::to_value(&o).unwrap();
        assert_eq!(v["type"], "number");
        assert_eq!(v["min"], 0.1);
        assert_eq!(v["value"], 0.4);
        let back: DeviceOption = serde_json::from_value(v).unwrap();
        assert_eq!(back, o);
        assert_eq!(o.check(&json!(5.0)).unwrap(), json!(1.0));
        assert!(o.check(&json!("x")).is_err());
        let b = DeviceOption::boolean("x", "X", "", true, false);
        assert_eq!(b.check(&json!(false)).unwrap(), json!(false));
        assert!(b.check(&json!(1)).is_err());
    }

    #[test]
    fn choice_and_color_options() {
        let c = DeviceOption::choice("mode", "Mode", "", &["A", "B"], "A", "A");
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["type"], "choice");
        assert_eq!(v["options"], json!(["A", "B"]));
        assert_eq!(c.check(&json!("B")).unwrap(), json!("B"));
        assert!(c.check(&json!("C")).is_err());

        let k = DeviceOption::color("tint", "Tint", "", Rgb::new(255, 0, 0), Rgb::WHITE);
        let v = serde_json::to_value(&k).unwrap();
        assert_eq!(v["type"], "color");
        assert_eq!(v["value"], "#ff0000");
        assert_eq!(v["default"], "#ffffff");
        assert_eq!(serde_json::from_value::<DeviceOption>(v).unwrap(), k);
        assert_eq!(k.check(&json!("#00FF7f")).unwrap(), json!("#00ff7f"));
        assert_eq!(k.check(&json!("00ff7f")).unwrap(), json!("#00ff7f"));
        assert!(k.check(&json!("#00ff7")).is_err());
        assert!(k.check(&json!(5)).is_err());
    }

    #[test]
    fn a_battery_whose_level_cant_be_told_is_charging_with_a_null_level() {
        let unknown = Battery::charging_unknown();
        assert_eq!(unknown.level(), None);
        assert_eq!(serde_json::to_value(unknown).unwrap(), json!({ "percent": null, "charging": true }));
        let back: Battery = serde_json::from_value(json!({ "percent": null, "charging": true })).unwrap();
        assert_eq!(back, unknown);
        let known = Battery { percent: 80, charging: false };
        assert_eq!(known.level(), Some(80));
        assert_eq!(serde_json::to_value(known).unwrap(), json!({ "percent": 80, "charging": false }));
        assert_eq!(serde_json::from_value::<Battery>(json!({ "percent": 80, "charging": false })).unwrap(), known);
    }
}
