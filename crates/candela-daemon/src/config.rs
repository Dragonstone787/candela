//! The configuration file (`config.json`) and command-line overrides.
//!
//! Reading it is lenient (`config/lenient.rs`): what this version can't read is set
//! aside under `unreadable` instead of stopping the service. The service reads it
//! and saves it through `config/store.rs`, which recovers a file that can't be
//! read at all and is the one writer of the file.

mod lenient;
mod store;

pub use lenient::check_numbers;

/// Reads a configuration file's text as the service reads `config.json` (see
/// `config/lenient.rs`): brought up to date by the same migrations, with what this
/// version can't read set aside under `unreadable`. Only text that isn't a JSON
/// object at all is an error.
pub fn parse_lenient(bytes: &[u8]) -> Result<Config, String> {
    lenient::parse(bytes).map(|parsed| parsed.config)
}
pub use store::{ConfigStore, HELD_LOOK, load_for_service, watch_held};

use anyhow::Context;
use candela_core::{Calibration, OutputCurve, Part, Placement, SceneSpec};
use candela_games::GamesConfig;
use candela_sensors::SensorConfig;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The file format this version writes. Raise it together with a new entry in
/// `lenient::MIGRATIONS` when the shape of the file changes.
pub const CURRENT_VERSION: u32 = 7;

fn d_version() -> u32 {
    CURRENT_VERSION
}

/// A part of the file this version couldn't read, kept as it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unreadable {
    /// Where it was, as a JSON pointer (`/profiles/Default/layers/2`).
    pub path: String,
    /// What was there.
    pub value: Value,
    /// Why it couldn't be read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// What this version wrote in its place, for a part of an object (a part of a
    /// list goes back by its index): it goes back only while that is still there,
    /// so a setting changed since isn't undone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<Value>,
}

fn d_bind() -> String {
    "127.0.0.1:7733".into()
}
fn d_fps() -> f32 {
    60.0
}
fn d_one() -> f32 {
    1.0
}
fn d_true() -> bool {
    true
}
fn d_profile() -> String {
    "Default".into()
}
fn d_openrgb_port() -> u16 {
    6742
}
fn d_screen_fps() -> u32 {
    30
}
fn d_profile_fade_ms() -> u32 {
    400
}

/// An OpenRGB SDK server to take devices from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenRgbServer {
    pub host: String,
    #[serde(default = "d_openrgb_port")]
    pub port: u16,
    #[serde(default = "d_true")]
    pub enabled: bool,
}

impl OpenRgbServer {
    /// Whether `other` is the same server: the same port, and the same host apart
    /// from upper and lower case and spaces around it.
    pub fn same_server(&self, other: &OpenRgbServer) -> bool {
        self.port == other.port && self.host.trim().eq_ignore_ascii_case(other.host.trim())
    }
}

/// The first server listed twice in `servers`, as `host:port`. Its devices would
/// be opened twice, so the settings refuse such a list.
pub fn openrgb_listed_twice(servers: &[OpenRgbServer]) -> Option<String> {
    servers
        .iter()
        .enumerate()
        .find(|(i, s)| servers[..*i].iter().any(|o| o.same_server(s)))
        .map(|(_, s)| format!("{}:{}", s.host.trim(), s.port))
}

pub use candela_core::products::asus::board::BoardShape;

/// A device in a slot of another one on the layout: a graphics card in a
/// motherboard's PCIe x16 slot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotMount {
    /// The board's device id.
    pub board: String,
    /// The slot's name in the board's drawing (`"PCIEX16_1"`).
    pub slot: String,
}

/// What a device that only takes lighting that stands still shows
/// ([`candela_core::OutputMode::Still`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StillShows {
    /// While its lighting moves, the effect of its own that comes closest, or one colour
    /// if none does.
    Effect,
    /// While its lighting moves, one colour that fits it.
    Colour,
    /// The accent colour, whatever its lighting does (but not with its lights off).
    Accent,
}

impl StillShows {
    /// What a device shows by the user's choice (`None`: the default), given whether it
    /// has effects of its own.
    pub fn of(chosen: Option<Self>, has_own: bool) -> Self {
        match chosen {
            Some(Self::Effect) | None if has_own => Self::Effect,
            Some(Self::Effect) | None => Self::Colour,
            Some(shows) => shows,
        }
    }
}

/// Per-device user settings, keyed by device id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceSettings {
    #[serde(default = "d_true")]
    pub enabled: bool,
    /// Display name chosen by the user.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub placement: Option<Placement>,
    /// The size of the device's drawing (mm) when `placement` was saved: when the
    /// drawing changes size (fans added to a hub port), the placement follows it
    /// instead of stretching the drawing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing_mm: Option<[f32; 2]>,
    /// Pieces of the device placed on their own (one fan of a hub, one strip of a
    /// chain). Like `placement`, saved per device, not per profile.
    #[serde(default)]
    pub parts: Vec<Part>,
    /// Devices with the same link move together on the layout (RAM sticks and their
    /// motherboard, the fans of a radiator). Only the layout editor uses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// The device's pump head (an AIO's) has been put on a motherboard's CPU
    /// socket by the service, or was found placed by hand: the service leaves it
    /// where the user puts it from then on (see `AppState::seat_pumps`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pump_placed: bool,
    /// What is on these headers of a motherboard (by [`Part::header`] name) stays
    /// with the board on the layout: the user put it back there. Everything else on
    /// a header is an item of its own (see `state::place_headers`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers_with_board: Vec<String>,
    /// What a motherboard Candela doesn't know by name looks like (form factor,
    /// screen, lit parts, memory slots): its drawing is made from this. Left out
    /// for an ATX board without extras, and for every other device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<BoardShape>,
    /// The PCIe slot a graphics card is in on the layout: it lies along that slot of
    /// that board and is linked with the board (see `AppState::seat_gpu`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount: Option<SlotMount>,
    /// LED counts for resizable zones, by zone index.
    #[serde(default)]
    pub zone_sizes: BTreeMap<usize, usize>,
    #[serde(default)]
    pub calibration: Calibration,
    /// How the device's 8-bit values are made from the light: the curve (`"srgb"`,
    /// `"linear"` for LEDs driven by PWM, or a gamma from 1.0 to 3.0) and temporal
    /// dithering. Left out while it is the default (sRGB, no dithering).
    #[serde(default, skip_serializing_if = "OutputCurve::is_default")]
    pub output: OutputCurve,
    /// What it shows if it only takes lighting that stands still. Left out while it is
    /// the default ([`StillShows::of`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still_shows: Option<StillShows>,
    /// Game reactions (the flashes and ripples that game events trigger) light this
    /// device too. Off keeps it out of every reaction, in every profile.
    #[serde(default = "d_true")]
    pub reactions: bool,
    /// Driver options chosen by the user (see `Device::options`), by key. Applied
    /// with `Device::set_option` every time the device is opened, before `start`.
    #[serde(default)]
    pub options: BTreeMap<String, Value>,
    /// The structured setup (an LS100's strips; see `Device::setup`), applied with
    /// `Device::set_setup` after the options every time the device is opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<Value>,
    /// What it shows while the PC sleeps or is off (see `sleep_lighting.rs`). Left
    /// out while it is left as it is.
    #[serde(default, skip_serializing_if = "crate::sleep_lighting::SleepLook::is_keep")]
    pub sleep: crate::sleep_lighting::SleepLook,
    /// While this lighting program runs, Candela hands the device (or only some of
    /// its parts) to it, and takes it back when the program ends (see
    /// `handoff.rs`). Left out: Candela keeps it, as it always did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand_to: Option<HandTo>,
}

/// A device handed to another lighting program while that program runs
/// (`DeviceSettings::hand_to`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandTo {
    /// The program, as `crate::vendors` names it ("iCUE").
    pub app: String,
    /// Only these parts of the device (a memory kit's sticks, by id: `"s1f"`):
    /// left to the program while it runs, the others stay lit by Candela. Empty:
    /// the whole device is handed back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<String>,
    /// The user confirmed what the device's fans do while it is handed back,
    /// needed when one would stay at a speed nothing else changes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirmed: bool,
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            name: None,
            placement: None,
            drawing_mm: None,
            parts: Vec::new(),
            link: None,
            pump_placed: false,
            headers_with_board: Vec::new(),
            board: None,
            mount: None,
            zone_sizes: BTreeMap::new(),
            calibration: Calibration::default(),
            output: OutputCurve::default(),
            still_shows: None,
            reactions: true,
            options: BTreeMap::new(),
            setup: None,
            sleep: crate::sleep_lighting::SleepLook::Keep,
            hand_to: None,
        }
    }
}

/// What an LCD screen shows. Which of these a screen offers follows from its
/// capabilities (see `crate::lcd::available_modes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LcdModeName {
    /// Candela draws a dashboard layout (screens that take live frames).
    Dashboard,
    /// The panel's built-in hardware monitor, fed with Candela's values.
    HardwareMonitor,
    /// A wallpaper built into the firmware.
    Wallpaper,
    /// A picture the user stored in the panel's flash memory.
    FlashImage,
    /// An animation built into the firmware.
    Animation,
    /// The device's own screen (an AIO's coolant display).
    Device,
    /// Candela sends nothing: the screen keeps showing what it shows.
    Idle,
    /// Screen off.
    Off,
}

impl LcdModeName {
    /// The name used in the API and the configuration.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dashboard => "dashboard",
            Self::HardwareMonitor => "hardware_monitor",
            Self::Wallpaper => "wallpaper",
            Self::FlashImage => "flash_image",
            Self::Animation => "animation",
            Self::Device => "device",
            Self::Idle => "idle",
            Self::Off => "off",
        }
    }
}

/// One label/value pair of a built-in hardware monitor, as templates with
/// `{signal}` or `{signal:decimals}` placeholders (`{{` and `}}` for braces).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotTemplate {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub value: String,
}

/// Settings of an LCD's built-in hardware monitor; unset fields take the screen's
/// defaults.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HwMonitorSettings {
    /// A layout id from the screen's capabilities, such as `"triple"`.
    pub layout: Option<String>,
    pub theme: Option<u8>,
    /// Templates for the slots, slot 0 first.
    pub slots: Option<Vec<SlotTemplate>>,
}

/// Per-screen settings for an LCD, keyed by its id. Unset fields take the
/// screen's defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LcdSettings {
    pub enabled: bool,
    pub mode: Option<LcdModeName>,
    /// A preset id (`"round_twin_rings"`) or a custom layout object. Kept as JSON
    /// so a layout this version can't read doesn't stop the configuration loading.
    pub layout: Option<Value>,
    /// Dashboard frame rate.
    pub fps: Option<f32>,
    /// Dashboard zoom around the middle of the screen, in percent (unset: 100).
    pub zoom: Option<u16>,
    /// Dashboard text and numbers, in percent on top of the zoom (unset: 100).
    pub text_size: Option<u16>,
    /// The dashboard's colours from the lighting (unset: the layout's own).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lighting: Option<crate::lcd::lighting::LcdLighting>,
    /// Backlight brightness in percent; unset: the screen keeps its own.
    pub brightness: Option<u8>,
    /// Built-in wallpaper, animation and flash slot for those modes, from 0.
    pub wallpaper: u8,
    pub animation: u8,
    pub flash_slot: u8,
    pub hw_monitor: HwMonitorSettings,
    /// Driver options, applied with `LcdDevice::set_option` before every start.
    pub options: BTreeMap<String, Value>,
    /// Other layouts while certain programs run: the first rule naming a program
    /// that runs wins; with none, `layout` shows.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<LayoutRule>,
    /// Layouts shown in turn with `layout`, while no rule's program runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<LayoutTurn>,
    /// Against burn-in: a still dashboard moves by a pixel now and then and dims
    /// after a long time unchanged. Unset: on for OLED panels, off otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub burn_in: Option<bool>,
}

/// Layouts a screen shows one after the other, beginning with its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutTurn {
    /// How long each of them shows, the screen's own too, in seconds.
    pub every_s: u16,
    /// Each a preset id or a layout object, as `LcdSettings::layout`.
    pub layouts: Vec<Value>,
}

/// A dashboard layout a screen shows while one of `programs` runs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutRule {
    /// Program names, such as `"cs2.exe"` (case and `.exe` don't matter).
    pub programs: Vec<String>,
    /// A preset id or a layout object, as `LcdSettings::layout`.
    pub layout: Value,
}

impl Default for LcdSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: None,
            layout: None,
            fps: None,
            zoom: None,
            text_size: None,
            lighting: None,
            brightness: None,
            wallpaper: 0,
            animation: 0,
            flash_slot: 0,
            hw_monitor: HwMonitorSettings::default(),
            options: BTreeMap::new(),
            rules: Vec::new(),
            turn: None,
            burn_in: None,
        }
    }
}

impl LcdSettings {
    /// The settings of screen `id` before anything was saved for it: the defaults,
    /// but turned off for a driver whose screens wait for the user
    /// (`candela_lcd::drivers::off_at_first`: Stream Decks, Ryujin and Coreliquid
    /// screens).
    pub fn first(id: &str) -> Self {
        let driver = id.split(':').next().unwrap_or(id);
        Self { enabled: !candela_lcd::drivers::off_at_first(driver), ..Self::default() }
    }
}

/// Screen capture for the `screen_ambience` effect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScreenConfig {
    /// Allow screen capture at all.
    #[serde(default = "d_true")]
    pub enabled: bool,
    /// Highest capture rate, in frames per second.
    #[serde(default = "d_screen_fps")]
    pub max_fps: u32,
}

impl Default for ScreenConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_fps: d_screen_fps(),
        }
    }
}

impl ScreenConfig {
    /// Highest `max_fps` the settings accept.
    pub const MAX_FPS: u32 = 60;

    /// The same settings in the capture crate's type.
    pub fn capture_settings(&self) -> candela_screen::ScreenSettings {
        candela_screen::ScreenSettings {
            enabled: self.enabled,
            max_fps: self.max_fps,
        }
    }
}

/// Everything stored in `config.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// The file's format. Files without one come from before versions (format 0);
    /// older formats are brought up to date when read, and the file is written in
    /// [`CURRENT_VERSION`].
    #[serde(default = "d_version")]
    pub version: u32,
    /// Parts of the file this version couldn't read (an effect a newer version
    /// added, a value written by mistake), in the order they were set aside. They
    /// are put back where they were whenever the file is read, so a version that
    /// reads them gets them back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreadable: Vec<Unreadable>,
    /// Address of the control website and API. Keep it on 127.0.0.1 unless you
    /// want every machine on your network to control your lights.
    #[serde(default = "d_bind")]
    pub bind: String,
    /// Also listen on this PC's address in the user's Tailscale network, whatever
    /// `bind` says, so their own devices there reach Candela (with the pairing code;
    /// see `web/tailscale.rs`).
    #[serde(default)]
    pub tailscale: bool,
    /// The pairing code browsers and tools on other computers present while the
    /// service listens on the network (see `web/pairing.rs`). Made when Settings
    /// first shows it; this PC never needs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing_code: Option<String>,
    /// Render rate in frames per second.
    #[serde(default = "d_fps")]
    pub fps: f32,
    /// Master brightness, 0..=1.
    #[serde(default = "d_one")]
    pub brightness: f32,
    /// The brightness before the lighting last went off, which turning it on
    /// with a hotkey, the Stream Deck or Home Assistant brings back (`quick.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lighting_restore: Option<f32>,
    /// Add virtual demo devices.
    #[serde(default)]
    pub demo: bool,
    /// Use the native USB HID drivers.
    #[serde(default = "d_true")]
    pub hid: bool,
    /// Also open devices whose drivers are untested on real hardware.
    #[serde(default)]
    pub experimental_drivers: bool,
    /// The modules (protocols, such as `"corsair_lighting_node"`) installed on the
    /// Modules page; the others' devices are neither looked for nor opened. `None`
    /// until the first device search decides it (see `modules.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modules: Option<Vec<String>>,
    /// Windows: Candela's icon in the notification area. When the service starts in
    /// the background it starts the Candela app (whose icon it is) unless that runs
    /// already (see `tray.rs`). Set in Settings → General.
    #[serde(default = "d_true")]
    pub tray_icon: bool,
    /// How Candela starts: the app's window at sign-in, and a delay before the
    /// devices are opened (Settings → General).
    #[serde(default)]
    pub startup: StartupConfig,
    #[serde(default)]
    pub openrgb: Vec<OpenRgbServer>,
    /// Lights on the network the user added (WLED, Govee, Nanoleaf, LIFX, Twinkly, Yeelight, WiZ, Philips Hue
    /// bridges, Elgato), with what Candela read of them (see `candela_net`). Their pairing
    /// tokens (a Hue bridge's keys) stay in this file: the API never shows them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub network_lights: Vec<candela_net::NetLight>,
    #[serde(default)]
    pub devices: BTreeMap<String, DeviceSettings>,
    /// The ids two devices with one serial number were told apart by (their USB port
    /// added): each keeps its id over restarts, whatever order the system lists them in
    /// (`devices/twin.rs`).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub twins: BTreeSet<String>,
    /// LCD screens (motherboard panel, AIO pump heads), by LCD id.
    #[serde(default)]
    pub lcds: BTreeMap<String, LcdSettings>,
    /// Dashboard windows: screens shown in a window on a monitor (`lcd/window.rs`).
    /// Their dashboard settings are under `lcds`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub window_screens: Vec<crate::lcd::window::WindowScreen>,
    /// Dashboard themes the user saved, beside Candela's (`GET /api/lcd/themes`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screen_themes: Vec<candela_lcd::render::Theme>,
    /// Dashboard layouts the user keeps ("My layouts", `GET /api/lcd/layouts`),
    /// for any screen of the kind each was made for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screen_layouts: Vec<SavedScreenLayout>,
    /// The key this PC signs the packs it exports with, in hexadecimal digits; made with
    /// the first one (`packs/signature.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack_key: Option<String>,
    /// Who made the packs that were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pack_makers: Vec<crate::packs::signature::Maker>,
    /// The X870E Extreme LCD panels Candela's own firmware update put the
    /// community's patched (streaming) firmware on, by panel key
    /// (`asus_rog_lcd::stream::panel_key`): the only panels offered live
    /// pictures. Set by such an update, cleared by any other update and by one that
    /// failed after its erase (`lcd/firmware.rs`). The panel itself can't tell.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lcd_patched_firmware: Vec<String>,
    /// Which screen goes with which device when neither names the other (an ELITE
    /// LCD cap and its COMMANDER CORE), as picked on the Devices page: by both
    /// serial numbers (`lcd/pairing.rs`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screen_picks: Vec<crate::lcd::pairing::ScreenPick>,
    /// The profile the user selected. An auto-profile rule may run another one
    /// for a while, but that switch is never stored here.
    #[serde(default = "d_profile")]
    pub active_profile: String,
    /// How long a profile switch crossfades, in milliseconds (by hand or by an
    /// auto-profile rule); 0 switches at once. Edits to the running scene are
    /// always immediate.
    #[serde(default = "d_profile_fade_ms")]
    pub profile_fade_ms: u32,
    #[serde(default)]
    pub profiles: BTreeMap<String, SceneSpec>,
    #[serde(default)]
    pub sensors: SensorConfig,
    /// Which part of the PC a source's readings belong to, where the user chose
    /// it on the Monitor page: by source key (`wireview/1A2B3C4D5E6F`), a part's
    /// key (`gpu:pci-1-0-0`) or `own` for a part of its own. Left out: as
    /// Candela decides (`sensor_parts.rs`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sensor_parts: BTreeMap<String, String>,
    /// The graphics cards' names, which comes first and whether the Monitor
    /// overview shows them as one, by the card's part key (its PCI address,
    /// `gpu:pci-1-0-0`). Left out: Candela's names and order, a panel each.
    #[serde(default, skip_serializing_if = "crate::sensor_parts::GraphicsCards::is_empty")]
    pub graphics_cards: crate::sensor_parts::GraphicsCards,
    /// GPU tuning: "Apply at start" and the values the user set, by GPU id. Off
    /// and empty by default: Candela only reads the cards.
    #[serde(default)]
    pub gpu: candela_gpu::GpuConfig,
    #[serde(default)]
    pub games: GamesConfig,
    /// Events fired when a signal crosses a value (`gpu_hot` when `gpu.temp` rises
    /// above 80), for the reactions of every profile. Global like the game
    /// integrations, which fire the other events. See `/api/thresholds`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thresholds: Vec<candela_core::signals::ThresholdRule>,
    /// Saved looks and own palettes of the lighting editor, for every profile.
    /// See `/api/lighting/library`.
    #[serde(default, skip_serializing_if = "crate::web::lighting::LightingLibrary::is_empty")]
    pub lighting_library: crate::web::lighting::LightingLibrary,
    /// Own animations and areas of the game effects' editor, for every profile. See
    /// `/api/lighting/animations`.
    #[serde(default, skip_serializing_if = "crate::web::animations::AnimationLibrary::is_empty")]
    pub animation_library: crate::web::animations::AnimationLibrary,
    /// Sensors made from others (coolant minus room, a moving average, ...),
    /// published as `sensor:calc/<id>`. See `calculated.rs`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calculated_sensors: Vec<crate::calculated::CalcSensor>,
    /// Alert rules: a condition and what to do while it holds (see `alerts.rs`).
    /// A file without the key gets the default notifications; an empty list
    /// stays empty.
    #[serde(default = "crate::alerts::default_rules")]
    pub alerts: Vec<crate::alerts::AlertRule>,
    /// The alerts that come with a reading only some PCs have and were added when it
    /// was first there (`alerts/offered.rs`), so none is added twice.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub alerts_offered: BTreeSet<String>,
    #[serde(default)]
    pub screen: ScreenConfig,
    /// Sound and the song playing, for lighting and LCD screens (see `audio.rs`).
    #[serde(default)]
    pub audio: crate::audio::AudioConfig,
    /// Elgato Wave Link: whether it was seen on this PC, re-arming its effects
    /// after sign-in and wake, which effects the user wants on and which channels
    /// and inputs re-arms leave out, by ids (see `wavelink.rs`). Kept by the Wave Link client while it runs; used only while
    /// the Wave Link module is installed, and kept when it is removed. Settings
    /// changed from these defaults install the module at first (`modules.rs`).
    #[serde(default)]
    pub wavelink: candela_audio::wavelink::Settings,
    /// Candela's own microphone effects, by the id the sound devices list the
    /// microphone by: its name when it was last listed, whether its effects are on
    /// and their settings (see `micfx.rs`). Used only while the Audio effects
    /// module is installed, and kept when it is removed. A microphone with its
    /// effects on or its settings changed installs the module at first
    /// (`modules.rs`). Settings from before the equaliser had its list of bands
    /// (0.1.19-beta.7) read as the same four bands (`candela_micfx::eq`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub micfx: BTreeMap<String, crate::micfx::Microphone>,
    /// The same for outputs (speakers, headphones), by the id the sound devices
    /// list the output by, with an output's settings (`candela_micfx::output`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub micfx_outputs: BTreeMap<String, crate::micfx::Output>,
    /// Settings saved under a name for outputs and microphones (see
    /// `micfx.rs`, **Saved presets**), made by "Import from other programs";
    /// applied only when the user chooses one on a device's page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub micfx_saved: Vec<crate::micfx::Saved>,
    /// Audio mixes (the Audio page's Mixer, see `mixes.rs`): the microphone
    /// the stream mix goes out of and the channels with their stream and monitor
    /// levels. Used only while the Audio effects module is installed, and kept
    /// when it is removed.
    #[serde(default, skip_serializing_if = "candela_audio::mixes::MixesConfig::is_empty")]
    pub mixes: candela_audio::mixes::MixesConfig,
    /// Programs' outputs and ChatMix tags by program file, ChatMix and the game
    /// profiles (see `audio_apps.rs`).
    #[serde(default, skip_serializing_if = "crate::audio_apps::AudioAppsConfig::is_default")]
    pub audio_apps: crate::audio_apps::AudioAppsConfig,
    /// The on-screen display over games (Windows); off unless turned on.
    #[serde(default)]
    pub osd: crate::osd::OsdConfig,
    /// Native graphics-card and RAM lighting over SMBus/I²C (PawnIO module folder,
    /// bus waiting, trusted ENE versions).
    #[serde(default)]
    pub smbus: candela_smbus::SmbusSettings,
    /// The lighting of graphics cards, RAM and other devices on the SMBus holds
    /// still while a game runs (see `game_hold.rs`). Off by default.
    #[serde(default)]
    pub hold_in_games: bool,
    /// Checking for and installing new versions.
    #[serde(default)]
    pub updates: crate::update::UpdateConfig,
    /// Settings → Expert: a more detailed log, and on Windows a console window
    /// showing it.
    #[serde(default)]
    pub developer: DeveloperConfig,
    /// Fan control, by device id and then channel id. Global: a running profile
    /// may set some channels over these (`profile_settings`), never changing them.
    /// Channels without an entry are unmanaged (never touched).
    #[serde(default)]
    pub fans: BTreeMap<String, BTreeMap<String, crate::fans::FanConfig>>,
    /// What test runs measured of the fans, by device id and then channel id: this PC's
    /// own, so it is in no export. (A field of its own beside `fans`, so that a version
    /// of Candela that doesn't know it leaves the fans' settings alone.)
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fan_measured: crate::fans::MeasuredFans,
    /// Shared fan curves, each with its sensors, that channels follow by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fan_curves: Vec<crate::fans::FanCurve>,
    /// Every managed fan and pump at full speed while a CPU, GPU or coolant
    /// temperature the curves follow is critical (see `fans/safety.rs`).
    #[serde(default)]
    pub fan_safety: crate::fans::FanSafety,
    /// What each profile sets besides its lighting (fan modes and curves, a GPU
    /// preset per card), by profile name; see `profile_settings.rs`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profile_settings: BTreeMap<String, crate::profile_settings::ProfileSettings>,
    /// The lighting while the screen is off or the PC is locked (Windows): kept,
    /// dimmed or off, without changing `brightness`. Off by default.
    #[serde(default)]
    pub idle: crate::session_events::IdleLighting,
    /// Global hotkeys (Windows); none by default (see `hotkeys.rs`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hotkeys: Vec<crate::hotkeys::Bound>,
    /// What a hotkey did shows on the screen for a moment. On by default.
    #[serde(default = "d_true")]
    pub hotkey_note: bool,
    /// The user's own keyboard layouts (the Keyboard layouts module, Windows; see
    /// `keyboard.rs`).
    #[serde(default, skip_serializing_if = "crate::keyboard::recipe::KeyboardConfig::is_empty")]
    pub keyboard: crate::keyboard::recipe::KeyboardConfig,
    /// Temperatures in the tray icon's tooltip, and a value as the icon (Windows;
    /// see `tray_temps.rs`).
    #[serde(default)]
    pub tray_temps: crate::tray_temps::TrayTemps,
    /// Home Assistant over MQTT: off by default (see `mqtt.rs`).
    #[serde(default)]
    pub mqtt: crate::mqtt::MqttConfig,
    /// Sensor history: what is logged and for how long (see `history.rs`). On by
    /// default.
    #[serde(default)]
    pub history: crate::history::HistorySettings,
    /// The website's appearance: light, dark or like the system, the theme for each
    /// (see `themes/appearance.rs`).
    #[serde(default)]
    pub appearance: crate::themes::appearance::Appearance,
    /// Home's dashboards, the automatic Overview first (see `dashboards.rs`);
    /// empty while only the automatic Overview is there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dashboards: Vec<crate::dashboards::Dashboard>,
    /// Where the owner found each of ASUS Power Detector+'s board temperatures
    /// on their card, by card model (`1043:89E3`): word (`w0`) → sensor on the
    /// board (`SU317`). Only labels: nothing is written to the card. See
    /// `gpu_sensors.rs`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gpu_board_sensors: BTreeMap<String, BTreeMap<String, String>>,
    /// Other lighting programs kept from starting with Windows, by program name:
    /// the user's choice and what Candela changed, to put it back exactly (see
    /// `vendor_startup.rs`). Empty unless the user turned one off.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vendor_autostart: BTreeMap<String, crate::vendor_startup::ProgramChoice>,
}

/// Settings → General and Expert, start-up: what happens when Candela starts with Windows
/// (whether it does is Windows' own setting: the login task and Run entries; see
/// `system/autostart.rs`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StartupConfig {
    /// The Candela app opens its window when it starts with Windows; otherwise
    /// only its icon comes up in the notification area.
    #[serde(default)]
    pub open_window: bool,
    /// At sign-in, the service waits this many seconds (at most
    /// [`MAX_STARTUP_DELAY_S`]) before it opens the devices: for PCs where a
    /// device or another driver needs a moment after Windows starts. The website
    /// answers meanwhile; started by hand later, it never waits.
    #[serde(default)]
    pub delay_s: u32,
}

/// The longest start-up delay.
pub const MAX_STARTUP_DELAY_S: u32 = 120;

/// Settings → Expert.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeveloperConfig {
    /// Log Candela's own parts at debug level (the log file, the console and
    /// `GET /api/log`). `RUST_LOG`, when set, decides instead.
    #[serde(default)]
    pub debug_log: bool,
    /// On Windows, open a console window that shows the log while Candela runs.
    #[serde(default)]
    pub console: bool,
    /// List each device's update rate (frames sent per second) with its part on
    /// the Monitor page. Off, they are still signals for dashboards, effects,
    /// alerts and calculated sensors.
    #[serde(default)]
    pub show_update_rates: bool,
}

/// Writes the automatic rules of `config` (as JSON) as files have them, so that an older
/// version keeps those it can't follow ([`candela_games::conditions::for_file`]).
pub fn rules_for_file(config: &mut serde_json::Value) {
    if let Some(rules) = config.pointer_mut("/games/auto_profiles") {
        candela_games::conditions::for_file(rules);
    }
}

impl Default for Config {
    fn default() -> Self {
        // An empty JSON object deserialises to the documented defaults.
        serde_json::from_str("{}").expect("defaults are valid")
    }
}

impl Config {
    pub fn default_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("candela")
            .join("config.json")
    }

    /// Loads the file, or returns defaults when it does not exist yet. Parts this
    /// version can't read are set aside (see `config/lenient.rs`); only a file that
    /// isn't JSON at all is an error. Changes nothing on disk: the service starts
    /// through [`load_for_service`], which also recovers such a file.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        lenient::parse(&bytes)
            .map(|parsed| parsed.config)
            .map_err(|e| anyhow::anyhow!("parsing {}: {e}", path.display()))
    }

    /// Writes the file atomically: a temporary file of its own, flushed to disk,
    /// then renamed over the old one.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let text = if self.games.auto_profiles.iter().any(|r| r.has_newer_condition()) {
            let mut file = serde_json::to_value(self)?;
            rules_for_file(&mut file);
            serde_json::to_string_pretty(&file)?
        } else {
            serde_json::to_string_pretty(self)?
        };
        store::write_atomic(path, text.as_bytes()).with_context(|| format!("writing {}", path.display()))
    }

    /// Lists each OpenRGB server once, where it first was; it is used if any of its
    /// entries was. Returns the servers that were listed more than once, as
    /// `host:port`.
    pub fn merge_openrgb(&mut self) -> Vec<String> {
        let mut merged = Vec::new();
        let mut kept: Vec<OpenRgbServer> = Vec::with_capacity(self.openrgb.len());
        for s in self.openrgb.drain(..) {
            match kept.iter_mut().find(|k| k.same_server(&s)) {
                Some(k) => {
                    k.enabled |= s.enabled;
                    let name = format!("{}:{}", k.host.trim(), k.port);
                    if !merged.contains(&name) {
                        merged.push(name);
                    }
                }
                None => kept.push(s),
            }
        }
        self.openrgb = kept;
        merged
    }

    /// Makes sure at least one profile exists and the active one is valid.
    pub fn ensure_profiles(&mut self) {
        if self.profiles.is_empty() {
            self.profiles
                .insert("Default".to_string(), SceneSpec::starter());
        }
        // Default game reactions still at their first, abrupt timings get the
        // longer ones (reactions the user changed stay as they are).
        for (name, scene) in &mut self.profiles {
            let n = scene.refresh_default_reactions();
            if n > 0 {
                tracing::info!("profile {name:?}: {n} game reactions now last longer, as the defaults do");
            }
        }
        if !self.profiles.contains_key(&self.active_profile)
            && let Some(first) = self.profiles.keys().next()
        {
            self.active_profile = first.clone();
        }
    }

    pub fn device(&self, id: &str) -> DeviceSettings {
        self.devices.get(id).cloned().unwrap_or_default()
    }

    pub fn lcd(&self, id: &str) -> LcdSettings {
        self.lcds.get(id).cloned().unwrap_or_else(|| LcdSettings::first(id))
    }
}

/// Command-line options that override the file for this run only (never saved).
#[derive(Clone, Debug, Default)]
pub struct Overrides {
    pub bind: Option<String>,
    pub fps: Option<f32>,
    pub demo: bool,
    pub no_hid: bool,
    pub experimental: bool,
    pub openrgb: Vec<OpenRgbServer>,
    pub web_dir: Option<PathBuf>,
    /// `--no-gpu-apply`: no GPU values at this start (`gpu/start_guard.rs`).
    pub no_gpu_apply: bool,
    /// `--open-local-api`: programs on this PC use the API without the local
    /// token (`local_token.rs`), for demo, development and test runs.
    pub open_local_api: bool,
    /// Hidden `--no-guard`: no emergency service in this run (`guard.rs`).
    pub no_guard: bool,
    /// Hidden `--guard-on-demo`, for tests: the emergency service with `--demo`, on
    /// the demo's virtual devices only (`guard.rs`).
    pub guard_on_demo: bool,
}

impl Overrides {
    pub fn bind(&self, cfg: &Config) -> String {
        self.bind.clone().unwrap_or_else(|| cfg.bind.clone())
    }
    pub fn fps(&self, cfg: &Config) -> f32 {
        self.fps.unwrap_or(cfg.fps).clamp(1.0, 240.0)
    }
    pub fn demo(&self, cfg: &Config) -> bool {
        cfg.demo || self.demo
    }
    pub fn hid(&self, cfg: &Config) -> bool {
        cfg.hid && !self.no_hid
    }
    pub fn experimental(&self, cfg: &Config) -> bool {
        cfg.experimental_drivers || self.experimental
    }
    /// The OpenRGB servers to use, each once (one in the file can be given on the
    /// command line too).
    pub fn openrgb(&self, cfg: &Config) -> Vec<OpenRgbServer> {
        let mut servers: Vec<OpenRgbServer> = Vec::new();
        for s in cfg.openrgb.iter().chain(&self.openrgb).filter(|s| s.enabled) {
            if !servers.iter().any(|o| o.same_server(s)) {
                servers.push(s.clone());
            }
        }
        servers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_gives_defaults() {
        let c: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(c.bind, "127.0.0.1:7733");
        assert!(c.hid && !c.demo);
        assert_eq!(c.fps, 60.0);
        // The icon in the notification area is on unless turned off; which modules
        // are installed is decided by the first device search.
        assert!(c.tray_icon && c.modules.is_none());
        // Profile switches crossfade for 0.4 s.
        assert_eq!(c.profile_fade_ms, 400);
    }

    #[test]
    fn output_curves_are_saved_only_when_set() {
        use candela_core::{Gamma, OutputCurve};
        let mut c = Config::default();
        c.devices.insert("plain".into(), DeviceSettings::default());
        let leds = DeviceSettings {
            output: OutputCurve { gamma: Gamma::Linear, dither: true },
            ..Default::default()
        };
        c.devices.insert("leds".into(), leds);
        let text = serde_json::to_string(&c).unwrap();
        assert!(text.contains(r#""output":{"gamma":"linear","dither":true}"#), "{text}");
        assert_eq!(text.matches("\"output\"").count(), 1, "the default is left out");
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.device("leds").output, OutputCurve { gamma: Gamma::Linear, dither: true });
        assert!(back.device("plain").output.is_default());
        let g: DeviceSettings = serde_json::from_str(r#"{ "output": { "gamma": 2.2 } }"#).unwrap();
        assert_eq!(g.output, OutputCurve { gamma: Gamma::Power(2.2), dither: false });
    }

    #[test]
    fn what_a_still_only_device_shows_is_saved_only_when_chosen() {
        use StillShows::*;
        // The default follows whether it has effects of its own.
        assert_eq!((StillShows::of(None, true), StillShows::of(None, false)), (Effect, Colour));
        // Chosen before its effects were gone (another version, another PC).
        assert_eq!(StillShows::of(Some(Effect), false), Colour);
        for shows in [Colour, Accent] {
            assert_eq!((StillShows::of(Some(shows), true), StillShows::of(Some(shows), false)), (shows, shows));
        }
        let text = |still_shows| serde_json::to_string(&DeviceSettings { still_shows, ..Default::default() }).unwrap();
        assert!(!text(None).contains("still_shows"));
        let accent = text(Some(Accent));
        assert!(accent.contains(r#""still_shows":"accent""#), "{accent}");
        assert_eq!(serde_json::from_str::<DeviceSettings>(&accent).unwrap().still_shows, Some(Accent));
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("candela-test-{}", std::process::id()));
        let path = dir.join("config.json");
        let mut c = Config::default();
        c.ensure_profiles();
        c.devices.insert("x".into(), DeviceSettings::default());
        c.devices
            .get_mut("x")
            .unwrap()
            .zone_sizes
            .insert(1, 120);
        c.save(&path).unwrap();
        let back = Config::load(&path).unwrap();
        assert_eq!(back, c);
        std::fs::remove_dir_all(dir).ok();
    }

    /// A configuration written before driver options, auto-profiles, adapters and
    /// screen capture existed still loads, with defaults for the new fields.
    #[test]
    fn old_config_without_new_fields_loads() {
        let old = r#"{
            "bind": "127.0.0.1:7733", "fps": 60.0, "brightness": 0.8, "demo": true, "hid": true,
            "experimental_drivers": false, "openrgb": [],
            "devices": { "virtual:fan1": { "enabled": true, "name": "Front fan", "placement": null,
                                           "zone_sizes": { "0": 20 },
                                           "calibration": { "brightness": 1.0, "balance": [1.0, 1.0, 1.0] } } },
            "active_profile": "Default",
            "profiles": { "Default": { "layers": [], "reactions": [] } },
            "games": { "war_thunder": { "enabled": true, "url": "http://127.0.0.1:8111", "player_name": "me" } }
        }"#;
        let c: Config = serde_json::from_str(old).unwrap();
        let fan = c.device("virtual:fan1");
        assert_eq!(fan.name.as_deref(), Some("Front fan"));
        assert!(fan.options.is_empty());
        assert!(fan.parts.is_empty());
        assert!(c.profiles["Default"].devices.is_empty(), "every device linked");
        assert_eq!(fan.zone_sizes.get(&0), Some(&20));
        assert!(c.games.adapters);
        assert!(c.games.auto_profiles.is_empty());
        assert_eq!(c.games.war_thunder.player_name.as_deref(), Some("me"));
        assert_eq!(c.screen, ScreenConfig::default());
        assert!(c.screen.enabled && c.screen.max_fps == 30);
        assert!(c.lcds.is_empty());
        assert_eq!(c.lcd("asus_rog_lcd:0b05:1c83:X"), LcdSettings::default());
        // Fan safety on with its defaults, idle dimming off.
        assert_eq!(c.fan_safety, crate::fans::FanSafety::default());
        assert_eq!(c.idle.factor(true, true), 1.0);
    }

    #[test]
    fn lcd_settings_round_trip_and_partial_entries_load() {
        let mut c = Config::default();
        let mut s = LcdSettings {
            mode: Some(LcdModeName::HardwareMonitor),
            layout: Some(serde_json::json!("round_power")),
            brightness: Some(70),
            ..Default::default()
        };
        s.hw_monitor.slots = Some(vec![SlotTemplate {
            label: "CPU".into(),
            value: "{cpu.temp:1} °C".into(),
        }]);
        s.options.insert("on_stop".into(), serde_json::json!("Screen off"));
        c.lcds.insert("virtual_lcd:motherboard".into(), s.clone());
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.lcd("virtual_lcd:motherboard"), s);

        // A hand-written entry with only some fields, and a layout this version
        // can't draw, still loads.
        let partial: Config = serde_json::from_str(
            r#"{ "lcds": { "x": { "mode": "dashboard", "layout": { "elements": [ { "type": "hologram" } ] } } } }"#,
        )
        .unwrap();
        let x = partial.lcd("x");
        assert!(x.enabled);
        assert_eq!(x.mode, Some(LcdModeName::Dashboard));
        assert!(x.layout.is_some() && x.fps.is_none() && x.options.is_empty());
        use LcdModeName::*;
        for m in [Dashboard, HardwareMonitor, Wallpaper, FlashImage, Animation, Device, Idle, Off] {
            assert_eq!(serde_json::to_value(m).unwrap(), m.as_str());
            assert_eq!(serde_json::from_value::<LcdModeName>(m.as_str().into()).unwrap(), m);
        }
    }

    #[test]
    fn fan_settings_round_trip_and_old_files_have_none() {
        use crate::fans::{FanConfig, FanMode};
        let old: Config = serde_json::from_str(r#"{ "demo": true }"#).unwrap();
        assert!(old.fans.is_empty(), "every channel unmanaged");
        let mut c = Config::default();
        let fixed = FanConfig {
            mode: FanMode::Fixed,
            duty: Some(45.0),
            label: Some("Front intake".into()),
            ..Default::default()
        };
        c.fans.entry("virtual:hub".into()).or_default().insert("port1".into(), fixed.clone());
        let text = serde_json::to_string(&c).unwrap();
        assert!(text.contains(r#""fans":{"virtual:hub":{"port1":{"mode":"fixed","label":"Front intake","duty":45.0}}}"#), "{text}");
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.fans["virtual:hub"]["port1"], fixed);
        // A setting written by a newer version still loads.
        let newer: Config =
            serde_json::from_str(r#"{ "fans": { "d": { "c": { "mode": "curve", "future": 1 } } } }"#).unwrap();
        assert_eq!(newer.fans["d"]["c"].mode, FanMode::Curve);
    }

    #[test]
    fn device_options_round_trip() {
        let mut c = Config::default();
        let mut d = DeviceSettings::default();
        d.options.insert("power_limit".into(), serde_json::json!(0.5));
        c.devices.insert("x".into(), d);
        let text = serde_json::to_string(&c).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.device("x").options["power_limit"], serde_json::json!(0.5));
    }

    #[test]
    fn an_openrgb_server_listed_twice_is_used_once() {
        let server = |host: &str, enabled| OpenRgbServer {
            host: host.into(),
            port: 6742,
            enabled,
        };
        let mut cfg = Config {
            openrgb: vec![server("127.0.0.1", false), server("10.0.0.2", true), server(" LOCALHOST ", true), server("localhost", true)],
            ..Default::default()
        };
        // The command line can name one of the file's again.
        let ov = Overrides {
            openrgb: vec![server("10.0.0.2", true)],
            ..Default::default()
        };
        let used: Vec<String> = ov.openrgb(&cfg).into_iter().map(|s| s.host).collect();
        assert_eq!(used, ["10.0.0.2", " LOCALHOST "]);
        // The settings refuse such a list; reading the file merges it, in its first
        // place, used if any entry was.
        assert_eq!(openrgb_listed_twice(&cfg.openrgb).as_deref(), Some("localhost:6742"));
        assert_eq!(cfg.merge_openrgb(), ["LOCALHOST:6742"]);
        assert_eq!(cfg.openrgb, [server("127.0.0.1", false), server("10.0.0.2", true), server(" LOCALHOST ", true)]);
        assert_eq!(openrgb_listed_twice(&cfg.openrgb), None);
        assert!(cfg.merge_openrgb().is_empty());
        // Another port is another server.
        cfg.openrgb.push(OpenRgbServer { port: 6743, ..server("10.0.0.2", true) });
        assert_eq!(openrgb_listed_twice(&cfg.openrgb), None);
    }
}

/// A dashboard layout the user kept, with the kind of screen it suits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedScreenLayout {
    pub name: String,
    pub suits: candela_lcd::render::defaults::Suits,
    pub layout: candela_lcd::render::Layout,
}
